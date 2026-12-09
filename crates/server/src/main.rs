use {
    anyhow::{
        Context,
        Result,
        bail,
    },
    clap::{
        Parser,
        Subcommand,
    },
    std::{
        path::PathBuf,
        sync::Arc,
        time::Duration,
    },
};

mod content;
mod http;
mod mcp;

#[derive(Parser)]
#[command(name = "horei-server", about = "MCP server and static host for the Horei corpus")]
struct Cli {
    /// Where the corpus content is published: `gs://<bucket>` (hourei's CI publishes
    /// there) or a directory `horei-site publish --to` wrote.
    #[arg(long, env = "HOREI_CONTENT")]
    content: String,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// MCP over stdio (one JSON-RPC message per line), for local clients.
    McpStdio,
    /// HTTP: MCP at /mcp (streamable HTTP, stateless) and, if --static is given, the
    /// explorer's files everywhere else.
    Serve {
        #[arg(long, default_value = "127.0.0.1:8080")]
        listen: String,
        /// Directory with index.html, app.js and pkg/ (the `site` package).
        #[arg(long = "static")]
        static_dir: Option<PathBuf>,
        /// How often to look for a newly published version.
        #[arg(long, default_value_t = 60)]
        refresh_seconds: u64,
    },
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let store = horei_site::store::Store::parse(&cli.content)?;
    let content = Arc::new(content::Content::new(store));
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().context("starting the async runtime")?;

    // A store that cannot be read at all stops the server here.
    rt.block_on(content.start()).with_context(|| format!("loading content from {}", content.store.describe()))?;
    return match cli.cmd {
        Cmd::McpStdio => {
            let Some(version) = content.current() else {
                bail!("no content to serve: {}", content.status().error.unwrap_or_default());
            };
            stdio(&version.service)
        },
        Cmd::Serve { listen, static_dir, refresh_seconds } => rt.block_on(async move {
            let refresher = content.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(refresh_seconds.max(1)));
                tick.tick().await;
                loop {
                    tick.tick().await;
                    refresher.refresh().await;
                }
            });
            return http::serve(content, &listen, static_dir).await;
        }),
    };
}

fn stdio(service: &mcp::Service) -> Result<()> {
    use std::io::{
        BufRead,
        Write,
    };

    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let msg: serde_json::Value = match serde_json::from_str(&line) {
            Ok(m) => m,
            Err(e) => {
                let r = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": {
                        "code":- 32700,
                        "message": e.to_string()
                    }
                });
                writeln!(out, "{r}")?;
                out.flush()?;
                continue;
            },
        };
        let replies: Vec<serde_json::Value> = match &msg {
            serde_json::Value::Array(batch) => {
                batch.iter().filter_map(|m| service.handle(m)).collect()
            },
            m => service.handle(m).into_iter().collect(),
        };
        for r in replies {
            writeln!(out, "{r}")?;
        }
        out.flush()?;
    }
    return Ok(());
}
