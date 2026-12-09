//! `horei-deploy`: the Cloud Run deployment as an adastra program.
//!
//! Everything the deployment does happens here, so CI only runs this: default.nix
//! is instantiated (no build) for the image and the checks, and the graph builds
//! them when they changed (see `nix.rs`), checks before pushing.
//!
//! State lives in a GCS bucket (locked and revisioned by object generation). After
//! `apply`, `destroy` and `refresh` a sanitized copy of the state, with every
//! sensitive value replaced by a salted hash, is written next to it in the bucket
//! (and to `--sanitized` if given); pull requests run
//! `diff --against-sanitized --comment`, which never reads the real state.
mod auth;
mod gcs;
mod github;
mod graph;
mod image;
mod nix;
#[cfg(test)]
mod tests;

exterra_adastra::import!(pub google);

use {
    adastra::{
        Options,
        Registry,
        State,
        app::{
            Command,
            run,
        },
        gcs::GcsAuth,
        store::{
            FileStore,
            StateStore,
        },
    },
    anyhow::{
        Context,
        Result,
        anyhow,
        bail,
    },
    clap::{
        Parser,
        Subcommand,
    },
    graph::{
        Config,
        ImageSource,
    },
    std::{
        path::{
            Path,
            PathBuf,
        },
        sync::Arc,
    },
};

#[derive(Parser)]
#[command(name = "horei-deploy", about = "Deploy the Horei explorer and MCP server to Cloud Run")]
struct Cli {
    /// GCP project to deploy into.
    #[arg(long, env = "HOREI_GCP_PROJECT")]
    project: String,
    /// Cloud Run region.
    #[arg(long, env = "HOREI_GCP_REGION", default_value = "asia-northeast1")]
    region: String,
    /// Most Cloud Run instances to run at once (cost cap; idle is zero).
    #[arg(long, env = "HOREI_MAX_INSTANCES", default_value_t = 3)]
    max_instances: u32,
    /// Also serve on this domain (the apex of its own Cloud DNS zone).
    #[arg(long, env = "HOREI_DOMAIN", requires_all = ["dns_zone", "dns_project"])]
    domain: Option<String>,
    /// Cloud DNS managed zone holding `--domain`.
    #[arg(long, env = "HOREI_DNS_ZONE")]
    dns_zone: Option<String>,
    /// Project of `--dns-zone`.
    #[arg(long, env = "HOREI_DNS_PROJECT")]
    dns_project: Option<String>,
    /// Service name (also the Artifact Registry repository).
    #[arg(long, env = "HOREI_SERVICE", default_value = "horei")]
    name: String,
    /// Bucket hourei's CI publishes the corpus content to; default `<project>-content`.
    #[arg(long, env = "HOREI_CONTENT_BUCKET")]
    content_bucket: Option<String>,
    /// Nix file (or directory with `default.nix`) whose `image` is deployed and whose
    /// `checks` must build first. Instantiated, then built by the graph only when it
    /// changed.
    #[arg(long, env = "HOREI_NIX", default_value = ".")]
    nix: String,
    /// Deploy without building the checks first.
    #[arg(long)]
    skip_checks: bool,
    /// Push this docker archive instead of building the image.
    #[arg(long, env = "HOREI_IMAGE", conflicts_with = "image_ref")]
    image: Option<PathBuf>,
    /// Run an existing public image instead of pushing one (testing).
    #[arg(long, env = "HOREI_IMAGE_REF")]
    image_ref: Option<String>,
    /// Directory holding the Terraform provider binaries (`google`).
    #[arg(long, env = "HOREI_PROVIDERS", default_value = env!("HOREI_PROVIDERS_BUILD"))]
    providers: PathBuf,
    /// GCS bucket holding the state; default `<project>-tfstate`. It must exist
    /// (production shares one bucket across projects).
    #[arg(long, env = "HOREI_STATE_BUCKET")]
    state_bucket: Option<String>,
    /// Object name of the state within the bucket (`.json` is added).
    #[arg(long, env = "HOREI_STATE_KEY", default_value = "horei/state")]
    state_key: String,
    /// Keep the state in a local file instead of a bucket (testing).
    #[arg(long, env = "HOREI_STATE_FILE", conflicts_with = "state_bucket")]
    state_file: Option<PathBuf>,
    /// Also write the sanitized state to this file after a run.
    #[arg(long, env = "HOREI_SANITIZED")]
    sanitized: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create or update everything so it matches the graph.
    Apply,
    /// Delete everything the state knows about.
    Destroy,
    /// Show what `apply` would do, without changing anything.
    Diff {
        /// Diff against a (sanitized) state file instead of the store; a missing file
        /// means an empty state.
        #[arg(long, conflicts_with = "against_sanitized")]
        against: Option<PathBuf>,
        /// Diff against the sanitized state in the bucket instead of the real state.
        #[arg(long)]
        against_sanitized: bool,
        /// Post the diff to the pull request (GitHub Actions only).
        #[arg(long)]
        comment: bool,
    },
    /// Re-read every resource and record drift in the state.
    Refresh,
    /// Remove a stale lock left by a crashed run.
    Unlock,
    /// Write the sanitized state from the store without running anything.
    Sanitize,
    /// Print the service URL from the state.
    Url,
}

// Only ever one of these, so the size difference does not matter.
#[allow(clippy::large_enum_variant)]
enum Store {
    File(FileStore),
    Gcs(gcs::Bucket, String, adastra::gcs::GcsStore),
}

impl Store {
    async fn load_state(&self) -> Result<State> {
        return Ok(match self {
            Store::File(s) => s.load().await?.0,
            Store::Gcs(_, _, s) => s.load().await?.0,
        });
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let tokens = auth::var(auth::TOKEN_VAR).map(auth::Tokens).map(Arc::new);
    let project = cli.project.clone();

    // Only these build the graph from default.nix; the rest work on the state.
    let needs_image = matches!(cli.cmd, Cmd::Apply | Cmd::Diff { .. });
    let image = match (&cli.image, &cli.image_ref) {
        (Some(p), _) => ImageSource::Archive(
            p.canonicalize().with_context(|| format!("image archive {}", p.display()))?.display().to_string(),
        ),
        (None, Some(r)) => ImageSource::Reference(r.clone()),
        (None, None) if needs_image => ImageSource::Build(
            nix::eval(&cli.nix, "image").await.context("evaluating the image")?,
        ),
        (None, None) => ImageSource::Reference(String::new()),
    };
    let checks = if needs_image && !cli.skip_checks && cli.image_ref.is_none() {
        Some(nix::eval(&cli.nix, "checks").await.context("evaluating the checks")?)
    } else {
        None
    };
    let cfg = Config {
        project: project.clone(),
        region: cli.region.clone(),
        name: cli.name.clone(),
        image: image,
        max_instances: cli.max_instances,
        domain: cli.domain.as_ref().map(|name| graph::Domain {
            name: name.trim_end_matches('.').to_string(),
            zone: cli.dns_zone.clone().unwrap_or_default(),
            zone_project: cli.dns_project.clone().unwrap_or_default(),
        }),
        checks: checks,
        content_bucket: cli.content_bucket.clone().unwrap_or_else(|| format!("{project}-content")),
    };
    let store = match &cli.state_file {
        Some(p) => Store::File(FileStore::new(p)),
        None => {
            let bucket = cli.state_bucket.clone().unwrap_or_else(|| format!("{project}-tfstate"));
            let store_auth = 'store_auth: {
                let from_env =
                    || GcsAuth::from_env().map_err(|e| anyhow!("Google credentials for the state store: {e}"));
                if auth::var("GOOGLE_APPLICATION_CREDENTIALS").is_some() {
                    break 'store_auth from_env();
                }
                break 'store_auth match auth::var(auth::TOKEN_VAR) {
                    Some(t) => Ok(GcsAuth::AccessToken(t)),
                    None => from_env(),
                };
            }?;
            let endpoint =
                std::env::var("HOREI_GCS_ENDPOINT")
                    .ok()
                    .filter(|v| !v.is_empty())
                    .unwrap_or_else(|| "https://storage.googleapis.com".into());
            let b = gcs::Bucket::with_endpoint(&bucket, store_auth, &endpoint);
            let store = b.store(&cli.state_key)?;
            Store::Gcs(b, cli.state_key.clone(), store)
        },
    };
    if let Cmd::Url = cli.cmd {
        let state = store.load_state().await?;
        match state.current(&graph::id::service()) {
            Some(s) => println!("{}", s.outputs["uri"].as_str().unwrap_or("(unknown)")),
            None => bail!("the service is not in the state"),
        }
        return Ok(());
    }
    let mut registry = Registry::new();
    let inner = exterra_adastra::log_stderr(exterra_adastra::LogLevel::Warn);
    let provider_log = move |l: &exterra_adastra::ProviderLog| {
        if !["[DEBUG]", "[TRACE]", "[INFO]"].iter().any(|t| l.message.contains(t)) {
            inner(l);
        }
    };
    let host = exterra_adastra::Host::new_with_log(None, provider_log)?;
    google::register(&host, &mut registry, &cli.providers.join("google")).await.with_context(|| {
        format!("loading the Google provider from {}", cli.providers.display())
    })?;
    registry.register(image::PushedImageRegistration { tokens: tokens.clone() }).map_err(|e| anyhow!("{e}"))?;
    registry.register(nix::NixBuildRegistration {}).map_err(|e| anyhow!("{e}"))?;
    let options = Options::default();
    let graph = graph::graph(&cfg);
    if let Cmd::Diff { against, against_sanitized, comment } = &cli.cmd {
        let state = match (against, &store) {
            (Some(path), _) => {
                let path: &Path = path;
                match std::fs::read_to_string(path) {
                    Ok(text) => {
                        let json =
                            serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
                        State::from_json(json).map_err(|e| anyhow!("{}: {e}", path.display()))
                    },
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::new()),
                    Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
                }?
            },
            (None, Store::Gcs(bucket, key, _)) if *against_sanitized => {
                bucket.store(&gcs::sanitized_key(key))?.load().await?.0
            },
            (None, _) if *against_sanitized => bail!("--against-sanitized needs a bucket store"),
            (None, _) => store.load_state().await?,
        };
        let report = adastra::diff_with(&graph, &state, &registry, &options).await?;
        println!("{}", github::render(&report));
        let body = github::body(&report);
        if let Ok(path) = std::env::var("GITHUB_STEP_SUMMARY") {
            use std::io::Write;

            let markdown: &str = &body;
            let mut f =
                std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(&path)
                    .with_context(|| format!("opening {path}"))?;
            writeln!(f, "{markdown}")?;
        }
        if *comment {
            let body: &str = &body;
            async {
                let api = std::env::var("GITHUB_API_URL").unwrap_or_else(|_| "https://api.github.com".into());
                let repo = github::env("GITHUB_REPOSITORY")?;
                let token = github::env("GITHUB_TOKEN")?;
                let event: serde_json::Value =
                    serde_json::from_str(
                        &std::fs::read_to_string(github::env("GITHUB_EVENT_PATH")?).context("reading the event")?,
                    )?;
                let Some(number) = event["pull_request"]["number"].as_u64() else {
                    bail!("not a pull request event");
                };
                let client = reqwest::Client::new();
                let send = |req: reqwest::RequestBuilder| async {
                    let resp =
                        req
                            .bearer_auth(&token)
                            .header("accept", "application/vnd.github+json")
                            .header("user-agent", "horei-deploy")
                            .send()
                            .await?;
                    let status = resp.status();
                    let text = resp.text().await?;
                    if !status.is_success() {
                        bail!("GitHub answered {status}: {text}");
                    }
                    return Ok::<serde_json::Value, anyhow::Error>(
                        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
                    );
                };
                let mut existing = None;
                for page in 1.. {
                    let url = format!("{api}/repos/{repo}/issues/{number}/comments?per_page=100&page={page}");
                    let list = send(client.get(&url)).await?;
                    let Some(items) = list.as_array().filter(|a| !a.is_empty()) else {
                        break;
                    };
                    existing =
                        items
                            .iter()
                            .find(|c| c["body"].as_str().is_some_and(|b| b.starts_with(github::MARKER)))
                            .and_then(|c| c["id"].as_u64());
                    if existing.is_some() || items.len() < 100 {
                        break;
                    }
                }
                match existing {
                    Some(id) => {
                        let url = format!("{api}/repos/{repo}/issues/comments/{id}");
                        send(client.patch(&url).json(&serde_json::json!({
                            "body": body
                        }))).await?;
                    },
                    None => {
                        let url = format!("{api}/repos/{repo}/issues/{number}/comments");
                        send(client.post(&url).json(&serde_json::json!({
                            "body": body
                        }))).await?;
                    },
                }
                return Ok::<(), anyhow::Error>(());
            }.await.context("commenting on the pull request")?;
        }
        return Ok(());
    }
    let command = match cli.cmd {
        Cmd::Apply => Command::Apply,
        Cmd::Destroy => Command::Destroy,
        Cmd::Diff { .. } => Command::Diff,
        Cmd::Refresh => Command::Refresh,
        Cmd::Unlock => Command::Unlock,
        Cmd::Sanitize => return sanitize(&store, &registry, cli.sanitized.as_deref()).await,
        Cmd::Url => unreachable!(),
    };
    let result = match &store {
        Store::File(s) => run(command, &graph, &registry, s, &options).await,
        Store::Gcs(_, _, s) => run(command, &graph, &registry, s, &options).await,
    };

    // Whatever happened, the state that was saved is what the sanitized copy must
    // reflect; write it before reporting the error.
    let sanitized = match command {
        Command::Apply | Command::Destroy | Command::Refresh => {
            sanitize(&store, &registry, cli.sanitized.as_deref()).await
        },
        _ => Ok(()),
    };
    result?;
    sanitized?;
    if let Command::Apply = command {
        let state = store.load_state().await?;
        if let Some(s) = state.current(&graph::id::service()) {
            println!("service: {}", s.outputs["uri"].as_str().unwrap_or("(unknown)"));
        }
    }
    Ok(())
}

/// Sanitize the stored state and write it next to the state in the bucket
/// (`<key>.sanitized.json`, for bucket stores) and to `local` if given.
async fn sanitize(store: &Store, registry: &Registry, local: Option<&Path>) -> Result<()> {
    let state = store.load_state().await?;
    let clean = adastra::sanitize::sanitize(&state, registry).map_err(|e| anyhow!("{e}"))?;
    if let Some(local) = local {
        if let Some(dir) = local.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir)?;
            }
        }
        let mut encoded = serde_json::to_vec_pretty(&clean.to_json()).expect("state serializes");
        encoded.push(b'\n');
        std::fs::write(local, encoded).with_context(|| format!("writing {}", local.display()))?;
        eprintln!("sanitized state: {}", local.display());
    }
    if let Store::Gcs(bucket, key, _) = store {
        let key = gcs::sanitized_key(key);
        let copy = bucket.store(&key)?;
        let (_, revision) = copy.load().await?;
        copy.save(&clean, &revision).await?;
        eprintln!("sanitized state: {}", bucket.describe(&key));
    }
    return Ok(());
}
