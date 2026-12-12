#[cfg(test)]
mod tests;

use {
    crate::content::Content,
    horei_site::publish::content_key,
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
            async_trait,
        },
        responses::{
            Body,
            RangeError,
            body_empty,
            body_full,
            body_json,
            parse_ranges,
            response_416,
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

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const REVALIDATE: &str = "no-cache";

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

pub struct ContentFiles(pub Arc<Content>);

impl ContentFiles {
    pub async fn respond(&self, method: &http::Method, subpath: &str, headers: &http::HeaderMap) -> Response<Body> {
        if method != http::Method::GET && method != http::Method::HEAD {
            return status(StatusCode::METHOD_NOT_ALLOWED);
        }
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
            let identity = || {
                return Response::builder()
                    .header(header::CACHE_CONTROL, IMMUTABLE)
                    .header(header::ETAG, &f.etag)
                    .header(header::CONTENT_TYPE, content_type(Path::new(file)));
            };
            if let Some(r) = ranged(method, headers, &f.bytes, identity) {
                return r;
            }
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
                    .header(header::ACCEPT_RANGES, "bytes")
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
        return match self.0.store.get(&content_key(id, file)).await.map(|got| got.map(|(b, _)| b)) {
            Ok(Some(bytes)) => {
                let identity = || {
                    return Response::builder()
                        .header(header::CACHE_CONTROL, IMMUTABLE)
                        .header(header::CONTENT_TYPE, content_type(Path::new(file)));
                };
                if let Some(r) = ranged(method, headers, &bytes, identity) {
                    return r;
                }
                Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CACHE_CONTROL, IMMUTABLE)
                    .header(header::CONTENT_TYPE, content_type(Path::new(file)))
                    .body(if method == http::Method::HEAD {
                        body_empty()
                    } else {
                        body_full(bytes)
                    })
                    .unwrap()
            },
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

#[async_trait::async_trait]
impl Handler<Body> for ContentFiles {
    async fn handle(&self, args: HandlerArgs<'_>) -> Response<Body> {
        self.respond(&args.head.method, args.subpath, &args.head.headers).await
    }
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

pub fn etag_of(bytes: &[u8]) -> String {
    use sha2::Digest;

    let h = sha2::Sha256::digest(bytes);
    let hex: String = h.iter().take(12).map(|b| format!("{b:02x}")).collect();
    format!("\"{hex}\"")
}

pub struct Mcp(pub Arc<Content>);

#[async_trait::async_trait]
impl Handler<Body> for Mcp {
    async fn handle(&self, args: HandlerArgs<'_>) -> Response<Body> {
        if args.head.method != http::Method::POST {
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
        if bytes.len() > (4 << 20) as usize {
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

fn ranged(
    method: &http::Method,
    headers: &http::HeaderMap,
    bytes: &[u8],
    builder: impl FnOnce() -> http::response::Builder,
) -> Option<Response<Body>> {
    let spec = headers.get(header::RANGE)?.to_str().ok()?;
    let total = bytes.len() as u64;
    let (start, end) = match parse_ranges(spec, total) {
        Ok(rs) if rs.len() == 1 => rs[0],
        Ok(_) | Err(RangeError::Invalid(_)) => return None,
        Err(RangeError::Unsatisfiable) => return Some(response_416(total)),
    };
    let part = &bytes[start as usize .. end as usize];
    return Some(
        builder()
            .status(StatusCode::PARTIAL_CONTENT)
            .header(header::ACCEPT_RANGES, "bytes")
            .header(header::CONTENT_RANGE, format!("bytes {start}-{}/{total}", end - 1))
            .header(header::CONTENT_LENGTH, part.len())
            .body(if *method == http::Method::HEAD {
                body_empty()
            } else {
                body_full(part.to_vec())
            })
            .unwrap(),
    );
}

pub struct Static {
    etags: Mutex<HashMap<(PathBuf, u64, SystemTime), String>>,
    root: PathBuf,
}

impl Static {
    pub fn new(root: PathBuf) -> Static {
        return Static {
            root: root,
            etags: Default::default(),
        };
    }

    async fn respond(&self, method: &http::Method, subpath: &str, headers: &http::HeaderMap) -> Response<Body> {
        if method != http::Method::GET && method != http::Method::HEAD {
            return status(StatusCode::METHOD_NOT_ALLOWED);
        }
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

#[async_trait::async_trait]
impl Handler<Body> for Static {
    async fn handle(&self, args: HandlerArgs<'_>) -> Response<Body> {
        self.respond(&args.head.method, args.subpath, &args.head.headers).await
    }
}

fn status(code: StatusCode) -> Response<Body> {
    return Response::builder().status(code).body(body_empty()).unwrap();
}
