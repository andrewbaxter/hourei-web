#[cfg(test)]
mod tests;

use {
    crate::content::Content,
    horei_site::publish::{
        Manifest,
        content_key,
        manifest_key,
    },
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
        let bad_gateway = |why: String| {
            eprintln!("content: {why}");
            return Response::builder()
                .status(StatusCode::BAD_GATEWAY)
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .body(body_full(why.into_bytes()))
                .unwrap();
        };
        let manifest = match self.0.current().filter(|v| v.manifest.id == id) {
            Some(v) => v.manifest.clone(),
            None => match self.0.files.whole(&manifest_key(id), false).await {
                Ok(Some(bytes)) => match serde_json::from_slice::<Manifest>(&bytes) {
                    Ok(m) => m,
                    Err(e) => return bad_gateway(format!("reading content {id}: manifest: {e}")),
                },
                Ok(None) => return status(StatusCode::NOT_FOUND),
                Err(e) => return bad_gateway(format!("reading content {id}: {e:#}")),
            },
        };
        let Some(&total) = manifest.sizes.get(file) else {
            return status(StatusCode::NOT_FOUND);
        };
        let key = content_key(id, file);
        let etag = etag_of(key.as_bytes());
        let ctype = content_type(Path::new(file));
        let fetched = |got: anyhow::Result<Option<Arc<Vec<u8>>>>| {
            return match got {
                Ok(Some(bytes)) => Ok(bytes),
                Ok(None) => Err(format!("reading content {id}/{file}: missing from the store")),
                Err(e) => Err(format!("reading content {id}/{file}: {e:#}")),
            };
        };
        if let Some(spec) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
            match parse_ranges(spec, total) {
                Ok(rs) if rs.len() == 1 => {
                    let (start, end) = rs[0];
                    let r =
                        Response::builder()
                            .status(StatusCode::PARTIAL_CONTENT)
                            .header(header::CACHE_CONTROL, IMMUTABLE)
                            .header(header::ETAG, &etag)
                            .header(header::CONTENT_TYPE, ctype)
                            .header(header::ACCEPT_RANGES, "bytes")
                            .header(header::CONTENT_RANGE, format!("bytes {start}-{}/{total}", end - 1))
                            .header(header::CONTENT_LENGTH, end - start);
                    if *method == http::Method::HEAD {
                        return r.body(body_empty()).unwrap();
                    }
                    return match fetched(self.0.files.range(&key, start, end).await) {
                        Ok(bytes) => r.body(body_full(bytes.to_vec())).unwrap(),
                        Err(why) => bad_gateway(why),
                    };
                },
                Ok(_) | Err(RangeError::Invalid(_)) => { },
                Err(RangeError::Unsatisfiable) => return response_416(total),
            }
        }
        let gzip =
            total > 1024 && ctype == "application/json" &&
                accepted_encodings(headers).iter().any(|(_, enc)| *enc == "gzip");
        let etag = if gzip {
            format!("{}-gz\"", etag.trim_end_matches('"'))
        } else {
            etag
        };
        let r =
            Response::builder()
                .header(header::CACHE_CONTROL, IMMUTABLE)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::ETAG, &etag)
                .header(header::VARY, "Accept-Encoding")
                .header(header::CONTENT_TYPE, ctype);
        if etag_matches(headers, &etag) {
            return r.status(StatusCode::NOT_MODIFIED).body(body_empty()).unwrap();
        }
        if *method == http::Method::HEAD {
            return r.status(StatusCode::OK).header(header::CONTENT_LENGTH, total).body(body_empty()).unwrap();
        }
        if total > 16 << 20 {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CONTENT_RANGE, format!("bytes */{total}"))
                .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
                .body(
                    body_full(format!("{file} is read by range (Range: bytes=…); it has {total} bytes").into_bytes()),
                )
                .unwrap();
        }
        let body = match fetched(self.0.files.whole(&key, gzip).await) {
            Ok(b) => b,
            Err(why) => return bad_gateway(why),
        };
        let r = if gzip {
            r.header(header::CONTENT_ENCODING, "gzip")
        } else {
            r
        };
        return r
            .status(StatusCode::OK)
            .header(header::CONTENT_LENGTH, body.len())
            .body(body_full(body.to_vec()))
            .unwrap();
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
        let service = crate::mcp::Service {
            files: &self.0.files,
            version: &version,
        };
        let replies: Vec<Box<serde_json::value::RawValue>> = match &msg {
            serde_json::Value::Array(batch) => {
                let mut out = Vec::new();
                for m in batch {
                    out.extend(service.handle(m).await);
                }
                out
            },
            m => service.handle(m).await.into_iter().collect(),
        };
        if replies.is_empty() {
            return status(StatusCode::ACCEPTED);
        }
        let body = if msg.is_array() {
            let mut body = b"[".to_vec();
            for (i, r) in replies.iter().enumerate() {
                if i > 0 {
                    body.push(b',');
                }
                body.extend_from_slice(r.get().as_bytes());
            }
            body.push(b']');
            body
        } else {
            replies[0].get().as_bytes().to_vec()
        };
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .body(body_full(body))
            .unwrap()
    }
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
