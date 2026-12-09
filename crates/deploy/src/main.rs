mod auth;
mod gcs;
mod github;
mod graph;
mod image;
mod nix;
#[cfg(test)]
mod tests;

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

exterra_adastra::import!(pub google);

//# genemichaels-norm-skip
#[derive(Parser)]
#[command(name = "horei-deploy", about = "Deploy the Horei explorer and MCP server to Cloud Run")]
struct Cli {
    #[arg(long, env = "HOREI_GCP_PROJECT")]
    project: String,
    #[arg(long, env = "HOREI_GCP_REGION", default_value = "asia-northeast1")]
    region: String,
    #[arg(long, env = "HOREI_MAX_INSTANCES", default_value_t = 3)]
    max_instances: u32,
    #[arg(long, env = "HOREI_DOMAIN", requires_all = ["dns_zone", "dns_project"])]
    domain: Option<String>,
    #[arg(long, env = "HOREI_DNS_ZONE")]
    dns_zone: Option<String>,
    #[arg(long, env = "HOREI_DNS_PROJECT")]
    dns_project: Option<String>,
    #[arg(long, env = "HOREI_SERVICE", default_value = "horei")]
    name: String,
    #[arg(long, env = "HOREI_CONTENT_BUCKET")]
    content_bucket: Option<String>,
    #[arg(long, env = "HOREI_NIX", default_value = ".")]
    nix: String,
    #[arg(long)]
    skip_checks: bool,
    #[arg(long, env = "HOREI_IMAGE", conflicts_with = "image_ref")]
    image: Option<PathBuf>,
    #[arg(long, env = "HOREI_IMAGE_REF")]
    image_ref: Option<String>,
    #[arg(long, env = "HOREI_PROVIDERS", default_value = env!("HOREI_PROVIDERS_BUILD"))]
    providers: PathBuf,
    #[arg(long, env = "HOREI_STATE_BUCKET")]
    state_bucket: Option<String>,
    #[arg(long, env = "HOREI_STATE_KEY", default_value = "horei/state")]
    state_key: String,
    #[arg(long, env = "HOREI_STATE_FILE", conflicts_with = "state_bucket")]
    state_file: Option<PathBuf>,
    #[arg(long, env = "HOREI_SANITIZED")]
    sanitized: Option<PathBuf>,
    #[command(subcommand)]
    cmd: Cmd,
}

//# genemichaels-norm-skip
#[derive(Subcommand)]
enum Cmd {
    Apply,
    Destroy,
    Diff {
        #[arg(long, conflicts_with = "against_sanitized")]
        against: Option<PathBuf>,
        #[arg(long)]
        against_sanitized: bool,
        #[arg(long)]
        comment: bool,
    },
    Refresh,
    Unlock,
    Sanitize,
    Url,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let tokens = auth::var(auth::TOKEN_VAR).map(auth::Tokens).map(Arc::new);
    let project = cli.project.clone();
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
