//! HTTP transport on htwrap: `POST /mcp` is MCP's streamable HTTP in its stateless
//! form (one JSON response per request, no session, no SSE);
//! `/content/latest.json` says which content version is shown (and why not the
//! latest, if it is not), `/content/<id>/<file>` serves a version's files
//! (immutable); the rest of the path space serves the static explorer when
//! `--static` is set.
use {
    anyhow::{
        Context,
        Result,
    },
    crate::content::Content,
    http::{
        Response,
        StatusCode,
        header,
    },
    http_body_util::BodyExt,
    htwrap::htserve::{
        handler::{
            Handler,
            HandlerArgs,
            Limits,
            PathRouter,
            async_trait,
        },
        responses::{
            Body,
            body_empty,
            body_full,
            body_json,
        },
    },
    std::{
        collections::HashMap,
        path::{
            Component,
            Path,
            PathBuf,
        },
        sync::{
            Arc,
            Mutex,
        },
        time::SystemTime,
    },
};

const MAX_BODY: usize = 4 << 20;

struct Mcp(Arc<Content>);

fn status(code: StatusCode) -> Response<Body> {
    return Response::builder().status(code).body(body_empty()).unwrap();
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
                let r = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": {
                        "code":- 32700,
                        "message": e.to_string()
                    }
                });
                return Response::builder()
                    .status(StatusCode::BAD_REQUEST)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(body_json(r))
                    .unwrap();
            },
        };
        let Some(version) = self.0.current() else {
            // Nothing loaded: say why, as a JSON-RPC error.
            let why = self.0.status().error.unwrap_or_else(|| "no content is loaded".into());
            let r = serde_json::json!({
                "jsonrpc": "2.0",
                "id": msg.get("id").cloned(),
                "error": {
                    "code":- 32603,
                    "message": format !("no corpus content is available: {why}")
                }
            });
            return Response::builder()
                .status(StatusCode::SERVICE_UNAVAILABLE)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(body_json(r))
                .unwrap();
        };
        let service = &version.service;
        let replies: Vec<serde_json::Value> = match &msg {
            serde_json::Value::Array(batch) => {
                batch.iter().filter_map(|m| service.handle(m)).collect()
            },
            m => service.handle(m).into_iter().collect(),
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

/// Static files. Everything under `_/` sits in a content-hashed directory (see the
/// site derivation in `default.nix`), so it is cached forever; every other path,
/// `index.html` above all, is revalidated by ETag. Compressed copies (`x.br`,
/// `x.gz`) next to a file are served when the client accepts them, so nothing is
/// compressed at request time.
struct Static {
    root: PathBuf,
    /// ETags by served file, keyed with size and mtime so edits in a dev tree are
    /// noticed; nix-built trees never change.
    etags: Mutex<HashMap<(PathBuf, u64, SystemTime), String>>,
}

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const REVALIDATE: &str = "no-cache";

fn content_type(p: &Path) -> &'static str {
    return match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "wasm" => "application/wasm",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };
}

/// Precompressed variants the client accepts, best first, as (file extension,
/// Content-Encoding).
fn accepted_encodings(headers: &http::HeaderMap) -> Vec<(&'static str, &'static str)> {
    let mut ok = Vec::new();
    for v in headers.get_all(header::ACCEPT_ENCODING) {
        for item in v.to_str().unwrap_or("").split(',') {
            let mut parts = item.split(';').map(str::trim);
            let name = parts.next().unwrap_or("").to_ascii_lowercase();
            let refused = parts.any(|p| {
                return p.strip_prefix("q=").and_then(|q| q.parse::<f32>().ok()).is_some_and(|q| q == 0.0);
            });
            if !refused {
                ok.push(name);
            }
        }
    }
    return [("br", "br"), ("gz", "gzip")].into_iter().filter(|(_, enc)| ok.iter().any(|o| o == enc)).collect();
}

fn etag_matches(headers: &http::HeaderMap, etag: &str) -> bool {
    return headers.get_all(header::IF_NONE_MATCH).iter().any(|v| {
        return v
            .to_str()
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .any(|t| t == "*" || t.trim_start_matches("W/") == etag);
    });
}

impl Static {
    fn new(root: PathBuf) -> Static {
        return Static {
            root: root,
            etags: Default::default(),
        };
    }

    async fn respond(&self, method: &http::Method, subpath: &str, headers: &http::HeaderMap) -> Response<Body> {
        if method != http::Method::GET && method != http::Method::HEAD {
            return status(StatusCode::METHOD_NOT_ALLOWED);
        }

        // Reject anything but plain descending segments.
        let rel = Path::new(subpath.trim_start_matches('/'));
        if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
            return status(StatusCode::NOT_FOUND);
        }
        let mut path = self.root.join(rel);
        if path.is_dir() {
            path = path.join("index.html");
        }
        if !path.is_file() {
            return status(StatusCode::NOT_FOUND);
        }
        let cache = if rel.starts_with("_") {
            IMMUTABLE
        } else {
            REVALIDATE
        };
        let mut file = path.clone();
        let mut encoding = None;
        for (ext, enc) in accepted_encodings(headers) {
            let mut name = path.clone().into_os_string();
            name.push(".");
            name.push(ext);
            let candidate = PathBuf::from(name);
            if candidate.is_file() {
                file = candidate;
                encoding = Some(enc);
                break;
            }
        }
        let Ok(meta) = tokio::fs::metadata(&file).await else {
            return status(StatusCode::NOT_FOUND);
        };
        let key = (file.clone(), meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH));
        let known = self.etags.lock().unwrap().get(&key).cloned();
        let mut data = None;
        let etag = match known {
            Some(e) => e,
            None => {
                let Ok(bytes) = tokio::fs::read(&file).await else {
                    return status(StatusCode::NOT_FOUND);
                };
                let e = etag_of(&bytes);
                self.etags.lock().unwrap().insert(key, e.clone());
                data = Some(bytes);
                e
            },
        };
        let mut r =
            Response::builder()
                .header(header::CACHE_CONTROL, cache)
                .header(header::ETAG, &etag)
                .header(header::VARY, "Accept-Encoding");
        if etag_matches(headers, &etag) {
            return r.status(StatusCode::NOT_MODIFIED).body(body_empty()).unwrap();
        }
        r =
            r
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, content_type(&path))
                .header(header::CONTENT_LENGTH, meta.len());
        if let Some(enc) = encoding {
            r = r.header(header::CONTENT_ENCODING, enc);
        }
        if method == http::Method::HEAD {
            return r.body(body_empty()).unwrap();
        }
        let data = match data {
            Some(d) => d,
            None => match tokio::fs::read(&file).await {
                Ok(d) => d,
                Err(_) => return status(StatusCode::NOT_FOUND),
            },
        };
        return r.body(body_full(data)).unwrap();
    }
}

/// The content store's versions: `latest.json` (the status, revalidated) and
/// `<id>/<file>` (immutable: a version never changes).
pub struct ContentFiles(pub Arc<Content>);

#[async_trait::async_trait]
impl Handler<Body> for ContentFiles {
    async fn handle(&self, args: HandlerArgs<'_>) -> Response<Body> {
        self.respond(&args.head.method, args.subpath, &args.head.headers).await
    }
}

impl ContentFiles {
    pub async fn respond(&self, method: &http::Method, subpath: &str, headers: &http::HeaderMap) -> Response<Body> {
        if method != http::Method::GET && method != http::Method::HEAD {
            return status(StatusCode::METHOD_NOT_ALLOWED);
        }

        // htwrap leaves the path percent-encoded; view ids are Japanese.
        let sub = match percent_encoding::percent_decode_str(subpath).decode_utf8() {
            Ok(s) => s.trim_start_matches('/').to_string(),
            Err(_) => return status(StatusCode::NOT_FOUND),
        };
        if sub == "latest.json" {
            let body = serde_json::to_vec(&self.0.status()).expect("status serializes");
            return Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "application/json")
                .header(header::CACHE_CONTROL, REVALIDATE)
                .body(if method == http::Method::HEAD {
                    body_empty()
                } else {
                    body_full(body)
                })
                .unwrap();
        }
        let Some((id, file)) = sub.split_once('/') else {
            return status(StatusCode::NOT_FOUND);
        };
        if id.is_empty() || Path::new(file).components().any(|c| !matches!(c, Component::Normal(_))) {
            return status(StatusCode::NOT_FOUND);
        }
        if let Some(v) = self.0.version(id) {
            let Some(f) = v.files.get(file) else {
                return status(StatusCode::NOT_FOUND);
            };
            let gzip = f.gzip.as_ref().filter(|_| {
                return accepted_encodings(headers).iter().any(|(_, enc)| *enc == "gzip");
            });
            let etag = if gzip.is_some() {
                format!("{}-gz\"", f.etag.trim_end_matches('"'))
            } else {
                f.etag.clone()
            };
            let mut r =
                Response::builder()
                    .header(header::CACHE_CONTROL, IMMUTABLE)
                    .header(header::ETAG, &etag)
                    .header(header::VARY, "Accept-Encoding")
                    .header(header::CONTENT_TYPE, content_type(Path::new(file)));
            if etag_matches(headers, &etag) {
                return r.status(StatusCode::NOT_MODIFIED).body(body_empty()).unwrap();
            }
            let bytes = match gzip {
                Some(g) => {
                    r = r.header(header::CONTENT_ENCODING, "gzip");
                    g
                },
                None => &f.bytes,
            };
            r = r.status(StatusCode::OK).header(header::CONTENT_LENGTH, bytes.len());
            return r.body(if method == http::Method::HEAD {
                body_empty()
            } else {
                body_full(bytes.clone())
            }).unwrap();
        }

        // A version no longer in memory (a page opened long before a switch).
        return match self.0.fetch_file(id, file).await {
            Ok(Some(bytes)) => Response::builder()
                .status(StatusCode::OK)
                .header(header::CACHE_CONTROL, IMMUTABLE)
                .header(header::CONTENT_TYPE, content_type(Path::new(file)))
                .body(if method == http::Method::HEAD {
                    body_empty()
                } else {
                    body_full(bytes)
                })
                .unwrap(),
            Ok(None) => status(StatusCode::NOT_FOUND),
            Err(e) => {
                let why = format!("reading content {id}/{file}: {e:#}");
                eprintln!("content: {why}");
                Response::builder()
                    .status(StatusCode::BAD_GATEWAY)
                    .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                    .body(body_full(why.into_bytes()))
                    .unwrap()
            },
        };
    }
}

/// Strong ETag of the bytes served (so each encoding has its own).
pub fn etag_of(bytes: &[u8]) -> String {
    use sha2::Digest;

    let h = sha2::Sha256::digest(bytes);
    let hex: String = h.iter().take(12).map(|b| format!("{b:02x}")).collect();
    format!("\"{hex}\"")
}

#[async_trait::async_trait]
impl Handler<Body> for Static {
    async fn handle(&self, args: HandlerArgs<'_>) -> Response<Body> {
        self.respond(&args.head.method, args.subpath, &args.head.headers).await
    }
}

pub async fn serve(content: Arc<Content>, listen: &str, static_dir: Option<PathBuf>) -> Result<()> {
    let log = loga::Log::new_root(loga::INFO);
    let mut router: PathRouter<Body> = PathRouter::default();
    router.insert("/mcp", Box::new(Mcp(content.clone()))).map_err(anyhow::Error::msg)?;
    router.insert("/content", Box::new(ContentFiles(content))).map_err(anyhow::Error::msg)?;
    if let Some(dir) = static_dir {
        router.insert("", Box::new(Static::new(dir))).map_err(anyhow::Error::msg)?;
    }
    let handler: Arc<dyn Handler<Body>> = Arc::new(router);
    let listener = tokio::net::TcpListener::bind(listen).await.with_context(|| format!("binding {listen}"))?;
    eprintln!("horei-server listening on http://{listen}/ (MCP at /mcp)");
    loop {
        let (stream, _) = listener.accept().await?;
        htwrap::htserve::handler::root_handle_http(&log, Limits::default(), handler.clone(), stream);
    }
}
#[cfg(test)]
mod tests;
