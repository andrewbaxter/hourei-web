mod content;
mod http;
mod mcp;
#[cfg(test)]
mod testdata;

use {
    aargvark::Aargvark,
    anyhow::{
        Context,
        Result,
        bail,
    },
    htwrap::htserve::{
        handler::{
            Handler,
            Limits,
            PathRouter,
        },
        responses::Body,
    },
    std::{
        path::PathBuf,
        sync::Arc,
        time::Duration,
    },
};

/// MCP server and static host for the Horei corpus
//# genemichaels-norm-skip
#[derive(Aargvark)]
struct Args {
    /// Where the corpus content is published: `gs://<bucket>` (hourei's CI publishes
    /// there) or a directory `horei-site publish --to` wrote. [env: HOREI_CONTENT]
    /// [required]
    content: Option<String>,
    cmd: Cmd,
}

//# genemichaels-norm-skip
#[derive(Aargvark)]
#[vark(break_help)]
enum Cmd {
    /// MCP over stdio (one JSON-RPC message per line), for local clients.
    McpStdio,
    /// HTTP: MCP at /mcp (streamable HTTP, stateless) and, if --static is given, the
    /// explorer's files everywhere else.
    Serve {
        /// [default: 127.0.0.1:8080]
        listen: Option<String>,
        /// Directory with index.html, app.js and pkg/ (the `site` package).
        #[vark(flag = "--static")]
        static_dir: Option<PathBuf>,
        /// How often to look for a newly published version. [default: 60]
        refresh_seconds: Option<u64>,
    },
}

fn main() -> Result<()> {
    let args = aargvark::vark::<Args>();
    let content = match args.content {
        Some(content) => content,
        None => match std::env::var("HOREI_CONTENT") {
            Ok(content) => content,
            Err(std::env::VarError::NotPresent) => {
                bail!("the following required arguments were not provided: --content <CONTENT>")
            },
            Err(std::env::VarError::NotUnicode(_)) => bail!("invalid UTF-8 in HOREI_CONTENT"),
        },
    };
    if let Cmd::Serve { static_dir: Some(dir), .. } = &args.cmd {
        if dir.as_os_str().is_empty() {
            bail!("a value is required for '--static <STATIC_DIR>' but none was supplied");
        }
    }
    let store = horei_site::store::Store::parse(&content)?;
    let content = Arc::new(content::Content::new(store));
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().context("starting the async runtime")?;
    return match args.cmd {
        Cmd::McpStdio => {
            rt
                .block_on(content.start())
                .with_context(|| format!("loading content from {}", content.files.store.describe()))?;
            let Some(version) = content.current() else {
                bail!("no content to serve: {}", content.status().error.unwrap_or_default());
            };

            use std::io::{
                BufRead,
                Write,
            };

            let service = mcp::Service {
                files: &content.files,
                version: &version,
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
                let replies: Vec<Box<serde_json::value::RawValue>> = rt.block_on(async {
                    return match &msg {
                        serde_json::Value::Array(batch) => {
                            let mut replies = Vec::new();
                            for m in batch {
                                replies.extend(service.handle(m).await);
                            }
                            replies
                        },
                        m => service.handle(m).await.into_iter().collect(),
                    };
                });
                for r in replies {
                    writeln!(out, "{r}")?;
                }
                out.flush()?;
            }
            Ok(())
        },
        Cmd::Serve { listen, static_dir, refresh_seconds } => rt.block_on(async move {
            let listen = listen.unwrap_or_else(|| "127.0.0.1:8080".to_string());
            let refresh_seconds = refresh_seconds.unwrap_or(60);
            let listen: &str = &listen;
            let log = loga::Log::new_root(loga::INFO);
            let mut router: PathRouter<Body> = PathRouter::default();
            router.insert("/mcp", Box::new(http::Mcp(content.clone()))).map_err(anyhow::Error::msg)?;
            router.insert("/content", Box::new(http::ContentFiles(content.clone()))).map_err(anyhow::Error::msg)?;
            if let Some(dir) = static_dir {
                router.insert("", Box::new(http::Static::new(dir))).map_err(anyhow::Error::msg)?;
            }
            let handler: Arc<dyn Handler<Body>> = Arc::new(router);
            let mut first = tokio::spawn({
                let content = content.clone();
                async move {
                    return content.start().await.is_ok();
                }
            });
            let first_done = tokio::time::timeout(Duration::from_secs(120), &mut first).await.ok();
            let listener = tokio::net::TcpListener::bind(listen).await.with_context(|| format!("binding {listen}"))?;
            eprintln!("horei-server listening on http://{listen}/ (MCP at /mcp)");
            tokio::spawn(async move {
                let loaded = match first_done {
                    Some(r) => r.unwrap_or(false),
                    None => first.await.unwrap_or(false),
                };
                if !loaded {
                    eprintln!(
                        "content: nothing to show yet from {}; checking again every {refresh_seconds}s",
                        content.files.store.describe()
                    );
                }
                let mut tick = tokio::time::interval(Duration::from_secs(refresh_seconds.max(1)));
                tick.tick().await;
                loop {
                    tick.tick().await;
                    content.refresh().await;
                }
            });
            loop {
                let (stream, _) = listener.accept().await?;
                htwrap::htserve::handler::root_handle_http(&log, Limits::default(), handler.clone(), stream);
            }
        }),
    };
}
