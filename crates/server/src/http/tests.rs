//! Static serving: cache policy by path, ETag revalidation, precompressed
//! variants chosen from Accept-Encoding.

use super::*;
use http::{HeaderMap, HeaderValue, Method};

fn tree() -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "horei-static-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(dir.join("_/abc/data")).unwrap();
    std::fs::write(dir.join("index.html"), "<html>index</html>").unwrap();
    std::fs::write(dir.join("_/abc/data/x.json"), "{\"plain\":true}").unwrap();
    std::fs::write(dir.join("_/abc/data/x.json.br"), "BR").unwrap();
    std::fs::write(dir.join("_/abc/data/x.json.gz"), "GZ").unwrap();
    dir
}

fn headers(pairs: &[(header::HeaderName, &str)]) -> HeaderMap {
    let mut h = HeaderMap::new();
    for (k, v) in pairs {
        h.append(k.clone(), HeaderValue::from_str(v).unwrap());
    }
    h
}

async fn body(r: Response<Body>) -> String {
    let bytes = r.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

fn hdr(r: &Response<Body>, k: header::HeaderName) -> Option<&str> {
    r.headers().get(k).map(|v| v.to_str().unwrap())
}

#[tokio::test]
async fn index_revalidates_and_answers_304() {
    let s = Static::new(tree());
    let r = s.respond(&Method::GET, "/", &HeaderMap::new()).await;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(hdr(&r, header::CACHE_CONTROL), Some("no-cache"));
    assert_eq!(
        hdr(&r, header::CONTENT_TYPE),
        Some("text/html; charset=utf-8")
    );
    let etag = hdr(&r, header::ETAG).unwrap().to_string();
    assert_eq!(body(r).await, "<html>index</html>");

    let r = s
        .respond(
            &Method::GET,
            "/",
            &headers(&[(header::IF_NONE_MATCH, &etag)]),
        )
        .await;
    assert_eq!(r.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(hdr(&r, header::ETAG), Some(etag.as_str()));
    assert_eq!(body(r).await, "");

    let r = s
        .respond(
            &Method::GET,
            "/",
            &headers(&[(header::IF_NONE_MATCH, "\"other\"")]),
        )
        .await;
    assert_eq!(r.status(), StatusCode::OK);
}

#[tokio::test]
async fn hashed_assets_are_immutable_and_precompressed() {
    let s = Static::new(tree());
    let path = "/_/abc/data/x.json";

    let r = s
        .respond(
            &Method::GET,
            path,
            &headers(&[(header::ACCEPT_ENCODING, "gzip, deflate, br")]),
        )
        .await;
    assert_eq!(hdr(&r, header::CACHE_CONTROL), Some(IMMUTABLE));
    assert_eq!(hdr(&r, header::CONTENT_ENCODING), Some("br"));
    assert_eq!(hdr(&r, header::CONTENT_TYPE), Some("application/json"));
    assert_eq!(hdr(&r, header::VARY), Some("Accept-Encoding"));
    let br_etag = hdr(&r, header::ETAG).unwrap().to_string();
    assert_eq!(body(r).await, "BR");

    let r = s
        .respond(
            &Method::GET,
            path,
            &headers(&[(header::ACCEPT_ENCODING, "br;q=0, gzip")]),
        )
        .await;
    assert_eq!(hdr(&r, header::CONTENT_ENCODING), Some("gzip"));
    assert_ne!(hdr(&r, header::ETAG), Some(br_etag.as_str()));
    assert_eq!(body(r).await, "GZ");

    let r = s.respond(&Method::GET, path, &HeaderMap::new()).await;
    assert_eq!(hdr(&r, header::CONTENT_ENCODING), None);
    assert_eq!(body(r).await, "{\"plain\":true}");

    let r = s
        .respond(
            &Method::HEAD,
            path,
            &headers(&[(header::ACCEPT_ENCODING, "br")]),
        )
        .await;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(hdr(&r, header::CONTENT_LENGTH), Some("2"));
    assert_eq!(body(r).await, "");
}

#[tokio::test]
async fn rejects_escapes_missing_files_and_writes() {
    let s = Static::new(tree());
    let none = HeaderMap::new();
    for p in ["/../etc/passwd", "/_/abc/../../index.html", "/missing.js"] {
        assert_eq!(
            s.respond(&Method::GET, p, &none).await.status(),
            StatusCode::NOT_FOUND,
            "{p}"
        );
    }
    assert_eq!(
        s.respond(&Method::POST, "/", &none).await.status(),
        StatusCode::METHOD_NOT_ALLOWED
    );
}

#[tokio::test]
async fn edited_files_get_a_new_etag() {
    let dir = tree();
    let s = Static::new(dir.clone());
    let r = s
        .respond(&Method::GET, "/index.html", &HeaderMap::new())
        .await;
    let first = hdr(&r, header::ETAG).unwrap().to_string();
    std::fs::write(dir.join("index.html"), "<html>edited, longer</html>").unwrap();
    let r = s
        .respond(
            &Method::GET,
            "/index.html",
            &headers(&[(header::IF_NONE_MATCH, &first)]),
        )
        .await;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(body(r).await, "<html>edited, longer</html>");
}
