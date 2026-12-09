mod auth;
mod gcs;
mod github;
mod graph;
mod image;
mod nix;
#[cfg(test)]
mod tests;

use {
    aargvark::Aargvark,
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

/// Deploy the Horei explorer and MCP server to Cloud Run
//# genemichaels-norm-skip
#[derive(Aargvark)]
struct Args {
    /// GCP project to deploy into. [env: HOREI_GCP_PROJECT] [required]
    project: Option<String>,
    /// Cloud Run region. [env: HOREI_GCP_REGION] [default: asia-northeast1]
    region: Option<String>,
    /// Most Cloud Run instances to run at once (cost cap; idle is zero). [env:
    /// HOREI_MAX_INSTANCES] [default: 3]
    max_instances: Option<u32>,
    /// Also serve on this domain (the apex of its own Cloud DNS zone). [env:
    /// HOREI_DOMAIN]
    domain: Option<String>,
    /// Cloud DNS managed zone holding `--domain`. [env: HOREI_DNS_ZONE]
    dns_zone: Option<String>,
    /// Project of `--dns-zone`. [env: HOREI_DNS_PROJECT]
    dns_project: Option<String>,
    /// Service name (also the Artifact Registry repository). [env: HOREI_SERVICE]
    /// [default: horei]
    name: Option<String>,
    /// Bucket hourei's CI publishes the corpus content to; default
    /// `<project>-content`. [env: HOREI_CONTENT_BUCKET]
    content_bucket: Option<String>,
    /// Nix file (or directory with `default.nix`) whose `image` is deployed and whose
    /// `checks` must build first. Instantiated, then built by the graph only when it
    /// changed. [env: HOREI_NIX] [default: .]
    nix: Option<String>,
    /// Deploy without building the checks first.
    skip_checks: Option<()>,
    /// Push this docker archive instead of building the image. [env: HOREI_IMAGE]
    image: Option<PathBuf>,
    /// Run an existing public image instead of pushing one (testing). [env:
    /// HOREI_IMAGE_REF]
    image_ref: Option<String>,
    /// Directory holding the Terraform provider binaries (`google`). [env:
    /// HOREI_PROVIDERS] [default: the providers this program was built with]
    providers: Option<PathBuf>,
    /// GCS bucket holding the state; default `<project>-tfstate`. It must exist
    /// (production shares one bucket across projects). [env: HOREI_STATE_BUCKET]
    state_bucket: Option<String>,
    /// Object name of the state within the bucket (`.json` is added). [env:
    /// HOREI_STATE_KEY] [default: horei/state]
    state_key: Option<String>,
    /// Keep the state in a local file instead of a bucket (testing). [env:
    /// HOREI_STATE_FILE]
    state_file: Option<PathBuf>,
    /// Also write the sanitized state to this file after a run. [env: HOREI_SANITIZED]
    sanitized: Option<PathBuf>,
    cmd: Cmd,
}

//# genemichaels-norm-skip
#[derive(Aargvark)]
#[vark(break_help)]
enum Cmd {
    /// Create or update everything so it matches the graph.
    Apply,
    /// Delete everything the state knows about.
    Destroy,
    /// Show what `apply` would do, without changing anything.
    Diff {
        /// Diff against a (sanitized) state file instead of the store; a missing file
        /// means an empty state.
        against: Option<PathBuf>,
        /// Diff against the sanitized state in the bucket instead of the real state.
        against_sanitized: Option<()>,
        /// Post the diff to the pull request (GitHub Actions only).
        comment: Option<()>,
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

fn env_path(flag: Option<PathBuf>, var: &str, arg: &str) -> Result<Option<PathBuf>> {
    let path = flag.or_else(|| std::env::var_os(var).map(PathBuf::from));
    if path.as_ref().is_some_and(|p| p.as_os_str().is_empty()) {
        bail!("a value is required for '{arg}' but none was supplied");
    }
    return Ok(path);
}

fn env_string(flag: Option<String>, var: &str) -> Result<Option<String>> {
    if flag.is_some() {
        return Ok(flag);
    }
    return match std::env::var(var) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(anyhow!("invalid UTF-8 in {var}")),
    };
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = aargvark::vark::<Args>();
    let Some(project) = env_string(args.project, "HOREI_GCP_PROJECT")? else {
        bail!("the following required arguments were not provided: --project <PROJECT>");
    };
    let region = env_string(args.region, "HOREI_GCP_REGION")?.unwrap_or_else(|| "asia-northeast1".to_string());
    let max_instances = match args.max_instances {
        Some(n) => n,
        None => match env_string(None, "HOREI_MAX_INSTANCES")? {
            Some(v) => v
                .parse::<i64>()
                .ok()
                .and_then(|n| u32::try_from(n).ok())
                .with_context(|| format!("invalid value '{v}' for '--max-instances <MAX_INSTANCES>'"))?,
            None => 3,
        },
    };
    let domain = env_string(args.domain, "HOREI_DOMAIN")?;
    let dns_zone = env_string(args.dns_zone, "HOREI_DNS_ZONE")?;
    let dns_project = env_string(args.dns_project, "HOREI_DNS_PROJECT")?;
    if domain.is_some() && (dns_zone.is_none() || dns_project.is_none()) {
        bail!("--domain <DOMAIN> requires --dns-zone <DNS_ZONE> and --dns-project <DNS_PROJECT>");
    }
    let name = env_string(args.name, "HOREI_SERVICE")?.unwrap_or_else(|| "horei".to_string());
    let content_bucket = env_string(args.content_bucket, "HOREI_CONTENT_BUCKET")?;
    let nix = env_string(args.nix, "HOREI_NIX")?.unwrap_or_else(|| ".".to_string());
    let image = env_path(args.image, "HOREI_IMAGE", "--image <IMAGE>")?;
    let image_ref = env_string(args.image_ref, "HOREI_IMAGE_REF")?;
    if image.is_some() && image_ref.is_some() {
        bail!("the argument '--image <IMAGE>' cannot be used with '--image-ref <IMAGE_REF>'");
    }
    let providers =
        env_path(
            args.providers,
            "HOREI_PROVIDERS",
            "--providers <PROVIDERS>",
        )?.unwrap_or_else(|| PathBuf::from(env!("HOREI_PROVIDERS_BUILD")));
    let state_bucket = env_string(args.state_bucket, "HOREI_STATE_BUCKET")?;
    let state_key = env_string(args.state_key, "HOREI_STATE_KEY")?.unwrap_or_else(|| "horei/state".to_string());
    let state_file = env_path(args.state_file, "HOREI_STATE_FILE", "--state-file <STATE_FILE>")?;
    if state_file.is_some() && state_bucket.is_some() {
        bail!("the argument '--state-file <STATE_FILE>' cannot be used with '--state-bucket <STATE_BUCKET>'");
    }
    let sanitized = env_path(args.sanitized, "HOREI_SANITIZED", "--sanitized <SANITIZED>")?;
    if let Cmd::Diff { against, against_sanitized, .. } = &args.cmd {
        if against.as_ref().is_some_and(|p| p.as_os_str().is_empty()) {
            bail!("a value is required for '--against <AGAINST>' but none was supplied");
        }
        if against.is_some() && against_sanitized.is_some() {
            bail!("the argument '--against <AGAINST>' cannot be used with '--against-sanitized'");
        }
    }
    let tokens = auth::var(auth::TOKEN_VAR).map(auth::Tokens).map(Arc::new);
    let needs_image = matches!(args.cmd, Cmd::Apply | Cmd::Diff { .. });
    let image = match (&image, &image_ref) {
        (Some(p), _) => ImageSource::Archive(
            p.canonicalize().with_context(|| format!("image archive {}", p.display()))?.display().to_string(),
        ),
        (None, Some(r)) => ImageSource::Reference(r.clone()),
        (None, None) if needs_image => ImageSource::Build(
            nix::eval(&nix, "image").await.context("evaluating the image")?,
        ),
        (None, None) => ImageSource::Reference(String::new()),
    };
    let checks = if needs_image && args.skip_checks.is_none() && image_ref.is_none() {
        Some(nix::eval(&nix, "checks").await.context("evaluating the checks")?)
    } else {
        None
    };
    let cfg = Config {
        project: project.clone(),
        region: region.clone(),
        name: name.clone(),
        image: image,
        max_instances: max_instances,
        domain: domain.as_ref().map(|name| graph::Domain {
            name: name.trim_end_matches('.').to_string(),
            zone: dns_zone.clone().unwrap_or_default(),
            zone_project: dns_project.clone().unwrap_or_default(),
        }),
        checks: checks,
        content_bucket: content_bucket.clone().unwrap_or_else(|| format!("{project}-content")),
    };
    let store = match &state_file {
        Some(p) => Store::File(FileStore::new(p)),
        None => {
            let bucket = state_bucket.clone().unwrap_or_else(|| format!("{project}-tfstate"));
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
            let store = b.store(&state_key)?;
            Store::Gcs(b, state_key.clone(), store)
        },
    };
    if let Cmd::Url = args.cmd {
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
    google::register(&host, &mut registry, &providers.join("google")).await.with_context(|| {
        format!("loading the Google provider from {}", providers.display())
    })?;
    registry.register(image::PushedImageRegistration { tokens: tokens.clone() }).map_err(|e| anyhow!("{e}"))?;
    registry.register(nix::NixBuildRegistration {}).map_err(|e| anyhow!("{e}"))?;
    let options = Options::default();
    let graph = graph::graph(&cfg);
    if let Cmd::Diff { against, against_sanitized, comment } = &args.cmd {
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
            (None, Store::Gcs(bucket, key, _)) if against_sanitized.is_some() => {
                bucket.store(&gcs::sanitized_key(key))?.load().await?.0
            },
            (None, _) if against_sanitized.is_some() => bail!("--against-sanitized needs a bucket store"),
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
        if comment.is_some() {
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
    let command = match args.cmd {
        Cmd::Apply => Command::Apply,
        Cmd::Destroy => Command::Destroy,
        Cmd::Diff { .. } => Command::Diff,
        Cmd::Refresh => Command::Refresh,
        Cmd::Unlock => Command::Unlock,
        Cmd::Sanitize => return sanitize(&store, &registry, sanitized.as_deref()).await,
        Cmd::Url => unreachable!(),
    };
    let result = match &store {
        Store::File(s) => run(command, &graph, &registry, s, &options).await,
        Store::Gcs(_, _, s) => run(command, &graph, &registry, s, &options).await,
    };
    let sanitized = match command {
        Command::Apply | Command::Destroy | Command::Refresh => {
            sanitize(&store, &registry, sanitized.as_deref()).await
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
