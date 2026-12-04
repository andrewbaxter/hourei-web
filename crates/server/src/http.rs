//! HTTP transport on htwrap: `POST /mcp` is MCP's streamable HTTP in its
//! stateless form (one JSON response per request, no session, no SSE), and the
//! rest of the path space serves the static explorer when `--static` is set.

use crate::mcp::Service;
use anyhow::{Context, Result};
use http::{header, Response, StatusCode};
use http_body_util::BodyExt;
use htwrap::htserve::handler::{async_trait, Handler, HandlerArgs, Limits, PathRouter};
use htwrap::htserve::responses::{body_empty, body_full, body_json, Body};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

const MAX_BODY: usize = 4 << 20;

struct Mcp(Arc<Service>);

fn status(code: StatusCode) -> Response<Body> {
    Response::builder().status(code).body(body_empty()).unwrap()
}

#[async_trait::async_trait]
impl Handler<Body> for Mcp {
    async fn handle(&self, args: HandlerArgs<'_>) -> Response<Body> {
        if args.head.method != http::Method::POST {
            // No server-initiated stream in the stateless profile.
            return Response::builder()
                .status(StatusCode::METHOD_NOT_ALLOWED)
                .header(header::ALLOW, "POST")
                .body(body_empty())
                .unwrap();
        }
        let bytes = match args.body.collect().await {
            Ok(c) => c.to_bytes(),
            Err(_) => return status(StatusCode::BAD_REQUEST),
        };
        if bytes.len() > MAX_BODY {
            return status(StatusCode::PAYLOAD_TOO_LARGE);
        }
        let msg: serde_json::Value = match serde_json::from_slice(&bytes) {
            Ok(m) => m,
            Err(e) => {
                let r = serde_json::json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":e.to_string()}});
                return Response::builder()
                    .status(StatusCode::BAD_REQUEST)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(body_json(r))
                    .unwrap();
            }
        };
        let replies: Vec<serde_json::Value> = match &msg {
            serde_json::Value::Array(batch) => {
                batch.iter().filter_map(|m| self.0.handle(m)).collect()
            }
            m => self.0.handle(m).into_iter().collect(),
        };
        if replies.is_empty() {
            return status(StatusCode::ACCEPTED);
        }
        let body = if msg.is_array() {
            serde_json::Value::Array(replies)
        } else {
            replies.into_iter().next().unwrap()
        };
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(body_json(body))
            .unwrap()
    }
}

struct Static(PathBuf);

fn content_type(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[async_trait::async_trait]
impl Handler<Body> for Static {
    async fn handle(&self, args: HandlerArgs<'_>) -> Response<Body> {
        if args.head.method != http::Method::GET && args.head.method != http::Method::HEAD {
            return status(StatusCode::METHOD_NOT_ALLOWED);
        }
        // Reject anything but plain descending segments.
        let rel = Path::new(args.subpath.trim_start_matches('/'));
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return status(StatusCode::NOT_FOUND);
        }
        let mut path = self.0.join(rel);
        if path.is_dir() {
            path = path.join("index.html");
        }
        match tokio::fs::read(&path).await {
            Ok(data) => Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, content_type(&path))
                .body(body_full(data))
                .unwrap(),
            Err(_) => status(StatusCode::NOT_FOUND),
        }
    }
}

pub async fn serve(service: Arc<Service>, listen: &str, static_dir: Option<PathBuf>) -> Result<()> {
    let log = loga::Log::new_root(loga::INFO);
    let mut router: PathRouter<Body> = PathRouter::default();
    router
        .insert("/mcp", Box::new(Mcp(service)))
        .map_err(anyhow::Error::msg)?;
    if let Some(dir) = static_dir {
        router
            .insert("", Box::new(Static(dir)))
            .map_err(anyhow::Error::msg)?;
    }
    let handler: Arc<dyn Handler<Body>> = Arc::new(router);
    let listener = tokio::net::TcpListener::bind(listen)
        .await
        .with_context(|| format!("binding {listen}"))?;
    eprintln!("horei-server listening on http://{listen}/ (MCP at /mcp)");
    loop {
        let (stream, _) = listener.accept().await?;
        htwrap::htserve::handler::root_handle_http(
            &log,
            Limits::default(),
            handler.clone(),
            stream,
        );
    }
}
