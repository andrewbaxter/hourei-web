//! The server against a bucket (fake-gcs-server, in the dev shell and
//! default.nix's checks): it shows what hourei publishes, follows new versions,
//! refuses content it cannot read while keeping what it shows, and does not
//! start without a readable store.

use super::*;
use crate::http::ContentFiles;
use horei_site::publish::{publish, Published};
use http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use http_body_util::BodyExt;
use std::path::{Path, PathBuf};

fn tempdir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("horei-content-{name}-{}", std::process::id()));
    match std::fs::remove_dir_all(&p) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => panic!("clearing {}: {e}", p.display()),
    }
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// A small content version as `horei-site generate` lays it out: the export
/// (with one view, whose id is Japanese), the indexes and a law.
fn content_data(out: &Path) {
    let view = "令和六年改正";
    let write = |rel: &str, text: &str| {
        let p = out.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "corpus.json",
        &serde_json::json!({
            "irVersion": horei_api::IR_VERSION,
            "views": [{"id": view, "source": "X", "title": "改正"}],
        })
        .to_string(),
    );
    write(
        "format.json",
        &serde_json::json!({"siteVersion": horei_api::SITE_VERSION}).to_string(),
    );
    write("index.json", "{}");
    write("law/X1.json", r#"{"law_id": "X1"}"#);
    write(&format!("view/{view}/index.json"), "{}");
    write(&format!("view/{view}/law/X1.json"), r#"{"law_id": "X1"}"#);
    // Large enough to be served compressed.
    write("padding.json", &format!("[{}]", vec!["0"; 2000].join(",")));
}

struct FakeGcs(std::process::Child);

impl Drop for FakeGcs {
    fn drop(&mut self) {
        // Best effort: the process may already have exited.
        if let Err(e) = self.0.kill() {
            eprintln!("stopping fake-gcs-server: {e}");
        }
        if let Err(e) = self.0.wait() {
            eprintln!("waiting for fake-gcs-server: {e}");
        }
    }
}

/// fake-gcs-server with one empty bucket, `content`; returns its endpoint.
fn fake_gcs(root: &Path) -> (FakeGcs, String) {
    let on_path = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join("fake-gcs-server").is_file()))
        .unwrap_or(false);
    assert!(
        on_path,
        "fake-gcs-server is not on PATH: run the tests in `nix-shell` (default.nix's checks provide it)"
    );
    // A directory per bucket under -data creates it.
    std::fs::create_dir_all(root.join("data/content")).unwrap();
    std::fs::write(root.join("data/content/placeholder"), "").unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let server = FakeGcs(
        std::process::Command::new("fake-gcs-server")
            .args([
                "-scheme",
                "http",
                "-host",
                "127.0.0.1",
                "-backend",
                "memory",
            ])
            .args(["-port", &port.to_string()])
            .args(["-public-host", &format!("127.0.0.1:{port}")])
            .args(["-data", root.join("data").to_str().unwrap()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("starting fake-gcs-server"),
    );
    for _ in 0..100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return (server, format!("http://127.0.0.1:{port}"));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("fake-gcs-server never listened on {port}");
}

async fn body(r: http::Response<htwrap::htserve::responses::Body>) -> Vec<u8> {
    r.into_body().collect().await.unwrap().to_bytes().to_vec()
}

#[tokio::test]
async fn follows_published_versions_and_refuses_what_it_cannot_read() {
    let root = tempdir("gcs");
    let (_server, endpoint) = fake_gcs(&root);
    // Read by the store when it is created.
    std::env::set_var("HOREI_GCS_ENDPOINT", &endpoint);
    std::env::set_var("GOOGLE_OAUTH_ACCESS_TOKEN", "test");

    // Nothing published: the server starts and says so.
    let content = Content::new(Store::parse("gs://content").unwrap());
    content.start().await.unwrap();
    assert!(content.current().is_none());
    assert!(content
        .status()
        .error
        .unwrap()
        .contains("nothing is published"));

    // hourei publishes a version; the server shows it.
    let v1 = root.join("v1");
    content_data(&v1);
    let publisher = Store::parse("gs://content").unwrap();
    let Published::New { manifest: m1, .. } =
        publish(&publisher, &v1, "commit1", 10).await.unwrap()
    else {
        panic!("expected a new version")
    };
    content.refresh().await;
    let status = content.status();
    assert_eq!(status.id.as_deref(), Some(m1.id.as_str()));
    assert_eq!(status.error, None);
    assert_eq!(status.source.as_deref(), Some("commit1"));

    // A second version: the server switches, and keeps the first for pages
    // still showing it.
    let v2 = root.join("v2");
    content_data(&v2);
    std::fs::write(v2.join("extra.json"), "{}").unwrap();
    let Published::New { manifest: m2, .. } =
        publish(&publisher, &v2, "commit2", 10).await.unwrap()
    else {
        panic!("expected a new version")
    };
    content.refresh().await;
    assert_eq!(content.current().unwrap().manifest.id, m2.id);
    assert!(content.version(&m1.id).is_some());

    // Files are served from memory, immutable, gzip when accepted; views'
    // Japanese ids arrive percent-encoded.
    let files = ContentFiles(Arc::new(content));
    let mut accept = HeaderMap::new();
    accept.insert(header::ACCEPT_ENCODING, HeaderValue::from_static("gzip"));
    let r = files
        .respond(&Method::GET, &format!("/{}/padding.json", m2.id), &accept)
        .await;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()[header::CONTENT_ENCODING], "gzip");
    assert!(r.headers()[header::CACHE_CONTROL]
        .to_str()
        .unwrap()
        .contains("immutable"));
    let view = format!(
        "/{}/view/{}/index.json",
        m2.id,
        percent_encoding::utf8_percent_encode("令和六年改正", percent_encoding::NON_ALPHANUMERIC)
    );
    let r = files.respond(&Method::GET, &view, &HeaderMap::new()).await;
    assert_eq!(r.status(), StatusCode::OK, "{view}");
    let r = files
        .respond(&Method::GET, "/latest.json", &HeaderMap::new())
        .await;
    assert_eq!(r.headers()[header::CACHE_CONTROL], "no-cache");
    let status: serde_json::Value = serde_json::from_slice(&body(r).await).unwrap();
    assert_eq!(status["id"], serde_json::json!(m2.id));
    let r = files
        .respond(
            &Method::GET,
            &format!("/{}/missing.json", m2.id),
            &HeaderMap::new(),
        )
        .await;
    assert_eq!(r.status(), StatusCode::NOT_FOUND);

    // Content in a newer export format than this build: refused with the
    // reason, and the version being shown stays.
    let after_m2 = |id: &str| Manifest {
        id: id.into(),
        previous: std::iter::once(m2.id.clone())
            .chain(m2.previous.iter().cloned())
            .collect(),
        ..m2.clone()
    };
    let newer = Manifest {
        ir_version: horei_api::IR_VERSION + 1,
        ..after_m2("newer")
    };
    let (_, generation) = publish::latest(&publisher).await.unwrap().unwrap();
    publisher
        .put(
            publish::MANIFEST,
            serde_json::to_vec(&newer).unwrap(),
            "application/json",
            Some(generation),
        )
        .await
        .unwrap();
    let content = &files.0;
    content.refresh().await;
    assert_eq!(content.current().unwrap().manifest.id, m2.id);
    let error = content.status().error.unwrap();
    assert!(error.contains("export format"), "{error}");

    // A version whose files are broken: refused, the shown one stays.
    let broken = Manifest {
        files: vec!["corpus.json".into()],
        ..after_m2("broken")
    };
    publisher
        .put(
            &content_key("broken", "corpus.json"),
            b"{}".to_vec(),
            "application/json",
            None,
        )
        .await
        .unwrap();
    let (_, generation) = publish::latest(&publisher).await.unwrap().unwrap();
    publisher
        .put(
            publish::MANIFEST,
            serde_json::to_vec(&broken).unwrap(),
            "application/json",
            Some(generation),
        )
        .await
        .unwrap();
    content.refresh().await;
    assert_eq!(content.current().unwrap().manifest.id, m2.id);
    let error = content.status().error.unwrap();
    assert!(error.contains("index.json is missing"), "{error}");

    // A fresh server (Cloud Run starts instances from nothing) while the
    // latest is in a newer data format: it shows the newest version it can
    // read, through the versions' own manifests, and says why.
    let unreadable = Manifest {
        site_version: horei_api::SITE_VERSION + 1,
        ..after_m2("newer-data")
    };
    publisher
        .put(
            &horei_site::publish::manifest_key("newer-data"),
            serde_json::to_vec(&unreadable).unwrap(),
            "application/json",
            None,
        )
        .await
        .unwrap();
    let (_, generation) = publish::latest(&publisher).await.unwrap().unwrap();
    publisher
        .put(
            publish::MANIFEST,
            serde_json::to_vec(&unreadable).unwrap(),
            "application/json",
            Some(generation),
        )
        .await
        .unwrap();
    let fresh = Content::new(Store::parse("gs://content").unwrap());
    fresh.start().await.unwrap();
    assert_eq!(fresh.current().unwrap().manifest.id, m2.id);
    let error = fresh.status().error.unwrap();
    assert!(error.contains("data format"), "{error}");
    assert!(error.contains("newer-data"), "{error}");

    // When no kept version is readable, nothing is shown, and the reasons are.
    let none_readable = Manifest {
        site_version: horei_api::SITE_VERSION + 1,
        previous: vec![],
        ..after_m2("alone")
    };
    let (_, generation) = publish::latest(&publisher).await.unwrap().unwrap();
    publisher
        .put(
            publish::MANIFEST,
            serde_json::to_vec(&none_readable).unwrap(),
            "application/json",
            Some(generation),
        )
        .await
        .unwrap();
    let fresh = Content::new(Store::parse("gs://content").unwrap());
    fresh.start().await.unwrap();
    assert!(fresh.current().is_none());
    let error = fresh.status().error.unwrap();
    assert!(error.contains("no published version"), "{error}");
    assert!(error.contains("alone"), "{error}");

    // A store that cannot be read at all stops the server at startup.
    let missing = Content::new(Store::parse("gs://no-such-bucket").unwrap());
    let e = missing.start().await.unwrap_err();
    assert!(format!("{e:#}").contains("no-such-bucket"), "{e:#}");
}
