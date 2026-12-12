use {
    crate::http::ContentFiles,
    horei_site::publish::{
        Published,
        content_key,
        publish,
    },
    http::{
        HeaderMap,
        HeaderValue,
        Method,
        StatusCode,
        header,
    },
    http_body_util::BodyExt,
    std::path::{
        Path,
        PathBuf,
    },
    super::*,
};

async fn body(r: http::Response<htwrap::htserve::responses::Body>) -> Vec<u8> {
    return r.into_body().collect().await.unwrap().to_bytes().to_vec();
}

fn content_data(out: &Path) {
    crate::testdata::write(out, 256);
    std::fs::write(out.join("padding.json"), format!("[{}]", vec![
        "0";
        2000
    ].join(","))).unwrap();
}

fn fake_gcs(root: &Path) -> (FakeGcs, String) {
    let on_path =
        std::env::var_os("PATH")
            .map(|p| std::env::split_paths(&p).any(|d| d.join("fake-gcs-server").is_file()))
            .unwrap_or(false);
    assert!(on_path, "fake-gcs-server is not on PATH: run the tests in `nix-shell` (default.nix's checks provide it)");
    std::fs::create_dir_all(root.join("data/content")).unwrap();
    std::fs::write(root.join("data/content/placeholder"), "").unwrap();
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let server =
        FakeGcs(
            std::process::Command::new("fake-gcs-server")
                .args(["-scheme", "http", "-host", "127.0.0.1", "-backend", "memory"])
                .args(["-port", &port.to_string()])
                .args(["-public-host", &format!("127.0.0.1:{port}")])
                .args(["-data", root.join("data").to_str().unwrap()])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("starting fake-gcs-server"),
        );
    for _ in 0 .. 100 {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return (server, format!("http://127.0.0.1:{port}"));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("fake-gcs-server never listened on {port}");
}

struct FakeGcs(std::process::Child);

impl Drop for FakeGcs {
    fn drop(&mut self) {
        if let Err(e) = self.0.kill() {
            eprintln!("stopping fake-gcs-server: {e}");
        }
        if let Err(e) = self.0.wait() {
            eprintln!("waiting for fake-gcs-server: {e}");
        }
    }
}

#[tokio::test]
async fn follows_published_versions_and_refuses_what_it_cannot_read() {
    let root = tempdir("gcs");
    let (_server, endpoint) = fake_gcs(&root);
    std::env::set_var("HOREI_GCS_ENDPOINT", &endpoint);
    std::env::set_var("GOOGLE_OAUTH_ACCESS_TOKEN", "test");
    let content = Content::new(Store::parse("gs://content").unwrap());
    content.start().await.unwrap();
    assert!(content.current().is_none());
    assert!(content.status().error.unwrap().contains("nothing is published"));
    let v1 = root.join("v1");
    content_data(&v1);
    let publisher = Store::parse("gs://content").unwrap();
    let Published::New { manifest: m1, .. } = publish(&publisher, &v1, "commit1", 10).await.unwrap() else {
        panic!("expected a new version")
    };
    content.refresh().await;
    let status = content.status();
    assert_eq!(status.id.as_deref(), Some(m1.id.as_str()));
    assert_eq!(status.error, None);
    assert_eq!(status.source.as_deref(), Some("commit1"));
    let v2 = root.join("v2");
    content_data(&v2);
    std::fs::write(v2.join("extra.json"), "{}").unwrap();
    let Published::New { manifest: m2, .. } = publish(&publisher, &v2, "commit2", 10).await.unwrap() else {
        panic!("expected a new version")
    };
    content.refresh().await;
    assert_eq!(content.current().unwrap().manifest.id, m2.id);
    let files = ContentFiles(Arc::new(content));
    let r = files.respond(&Method::GET, &format!("/{}/index.json", m1.id), &HeaderMap::new()).await;
    assert_eq!(r.status(), StatusCode::OK, "an older version stays readable");
    let pages = std::fs::metadata(v2.join(horei_search::decls::PAGES)).unwrap().len();
    let mut first_page = HeaderMap::new();
    first_page.insert(header::RANGE, HeaderValue::from_static("bytes=0-9"));
    let r = files.respond(&Method::GET, &format!("/{}/{}", m2.id, horei_search::decls::PAGES), &first_page).await;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(r.headers()[header::CONTENT_RANGE], format!("bytes 0-9/{pages}").as_str());
    let on_disk = std::fs::read(v2.join(horei_search::decls::PAGES)).unwrap();
    assert_eq!(body(r).await, on_disk[..10]);
    let mut accept = HeaderMap::new();
    accept.insert(header::ACCEPT_ENCODING, HeaderValue::from_static("gzip"));
    let r = files.respond(&Method::GET, &format!("/{}/padding.json", m2.id), &accept).await;
    assert_eq!(r.status(), StatusCode::OK);
    assert_eq!(r.headers()[header::CONTENT_ENCODING], "gzip");
    assert!(r.headers()[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
    let view =
        format!(
            "/{}/view/{}/index.json",
            m2.id,
            percent_encoding::utf8_percent_encode("令和六年改正", percent_encoding::NON_ALPHANUMERIC)
        );
    let r = files.respond(&Method::GET, &view, &HeaderMap::new()).await;
    assert_eq!(r.status(), StatusCode::OK, "{view}");
    let mut ranged = accept.clone();
    ranged.insert(header::RANGE, HeaderValue::from_static("bytes=1-4"));
    let r = files.respond(&Method::GET, &format!("/{}/padding.json", m2.id), &ranged).await;
    assert_eq!(r.status(), StatusCode::PARTIAL_CONTENT);
    assert!(r.headers().get(header::CONTENT_ENCODING).is_none());
    let total = std::fs::metadata(v2.join("padding.json")).unwrap().len();
    assert_eq!(r.headers()[header::CONTENT_RANGE], format!("bytes 1-4/{total}").as_str());
    assert_eq!(body(r).await, b"0,0,");
    ranged.insert(header::RANGE, HeaderValue::from_static("bytes=999999-"));
    let r = files.respond(&Method::GET, &format!("/{}/padding.json", m2.id), &ranged).await;
    assert_eq!(r.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    let r = files.respond(&Method::GET, "/latest.json", &HeaderMap::new()).await;
    assert_eq!(r.headers()[header::CACHE_CONTROL], "no-cache");
    let status: serde_json::Value = serde_json::from_slice(&body(r).await).unwrap();
    assert_eq!(status["id"], serde_json::json!(m2.id));
    let r = files.respond(&Method::GET, &format!("/{}/missing.json", m2.id), &HeaderMap::new()).await;
    assert_eq!(r.status(), StatusCode::NOT_FOUND);
    let after_m2 = |id: &str| Manifest {
        id: id.into(),
        previous: std::iter::once(m2.id.clone()).chain(m2.previous.iter().cloned()).collect(),
        ..m2.clone()
    };
    let newer = Manifest {
        ir_version: horei_api::IR_VERSION + 1,
        ..after_m2("newer")
    };
    let (_, generation) = publish::latest(&publisher).await.unwrap().unwrap();
    publisher
        .put(publish::MANIFEST, serde_json::to_vec(&newer).unwrap(), "application/json", Some(generation))
        .await
        .unwrap();
    let content = &files.0;
    content.refresh().await;
    assert_eq!(content.current().unwrap().manifest.id, m2.id);
    let error = content.status().error.unwrap();
    assert!(error.contains("export format"), "{error}");
    let broken = Manifest {
        files: vec!["outline.json".into()],
        ..after_m2("broken")
    };
    publisher.put(&content_key("broken", "outline.json"), b"{}".to_vec(), "application/json", None).await.unwrap();
    let (_, generation) = publish::latest(&publisher).await.unwrap().unwrap();
    publisher
        .put(publish::MANIFEST, serde_json::to_vec(&broken).unwrap(), "application/json", Some(generation))
        .await
        .unwrap();
    content.refresh().await;
    assert_eq!(content.current().unwrap().manifest.id, m2.id);
    let error = content.status().error.unwrap();
    assert!(error.contains("index.json is missing"), "{error}");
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
        .put(publish::MANIFEST, serde_json::to_vec(&unreadable).unwrap(), "application/json", Some(generation))
        .await
        .unwrap();
    let fresh = Content::new(Store::parse("gs://content").unwrap());
    fresh.start().await.unwrap();
    assert_eq!(fresh.current().unwrap().manifest.id, m2.id);
    let error = fresh.status().error.unwrap();
    assert!(error.contains("data format"), "{error}");
    assert!(error.contains("newer-data"), "{error}");
    let none_readable = Manifest {
        site_version: horei_api::SITE_VERSION + 1,
        previous: vec![],
        ..after_m2("alone")
    };
    let (_, generation) = publish::latest(&publisher).await.unwrap().unwrap();
    publisher
        .put(publish::MANIFEST, serde_json::to_vec(&none_readable).unwrap(), "application/json", Some(generation))
        .await
        .unwrap();
    let fresh = Content::new(Store::parse("gs://content").unwrap());
    fresh.start().await.unwrap();
    assert!(fresh.current().is_none());
    let error = fresh.status().error.unwrap();
    assert!(error.contains("no published version"), "{error}");
    assert!(error.contains("alone"), "{error}");
    let missing = Content::new(Store::parse("gs://no-such-bucket").unwrap());
    let e = missing.start().await.unwrap_err();
    assert!(format!("{e:#}").contains("no-such-bucket"), "{e:#}");
}

fn tempdir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("horei-content-{name}-{}", std::process::id()));
    match std::fs::remove_dir_all(&p) {
        Ok(()) => { },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => { },
        Err(e) => panic!("clearing {}: {e}", p.display()),
    }
    std::fs::create_dir_all(&p).unwrap();
    return p;
}
