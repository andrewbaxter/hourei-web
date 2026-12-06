//! Tests that need no Google account: the graph's shape and ordering with
//! mock resources, the sanitized-state round trip, the GCS store against
//! fake-gcs-server, and the image push against a local registry. The latter
//! two skip (loudly) when the servers are not on PATH; `nix-build -A checks`
//! provides them.

use crate::graph::{self, Config, ImageSource};
use adastra::store::{StateStore, StoreError};
use adastra::{
    ChangePolicy, Created, Graph, InstanceView, Json, Log, OpContext, OpError, Options, Registry,
    ResourceType, Schema, State, Value,
};
use serde_json::json;
use std::collections::BTreeMap;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

fn cfg(archive: &str) -> Config {
    Config {
        project: "proj".into(),
        region: "asia-northeast1".into(),
        name: "horei".into(),
        image: ImageSource::Archive(archive.into()),
        max_instances: 3,
        domain: None,
        checks: None,
        content_bucket: "proj-content".into(),
    }
}

/// Records creates and deletes; outputs are the inputs plus whatever the
/// real resource would compute, so references resolve.
struct Mock {
    log: Arc<Mutex<Vec<String>>>,
    extra: BTreeMap<&'static str, Json>,
}

impl ResourceType for Mock {
    async fn create(&self, ctx: &OpContext, inputs: &Json) -> Result<Created, OpError> {
        self.log
            .lock()
            .unwrap()
            .push(format!("create {}", ctx.node));
        let mut outputs = inputs.clone();
        for (k, v) in &self.extra {
            outputs[*k] = v.clone();
        }
        Ok(Created {
            outputs: Value::from(outputs),
            provider_state: Value::Null,
        })
    }

    async fn delete(
        &self,
        ctx: &OpContext,
        _instance: &InstanceView,
        _params: &Json,
    ) -> Result<(), OpError> {
        self.log
            .lock()
            .unwrap()
            .push(format!("delete {}", ctx.node));
        Ok(())
    }

    fn schema(&self) -> Schema {
        Schema::new().input(adastra::Pattern::root(), ChangePolicy::Replace)
    }

    async fn update(
        &self,
        _ctx: &OpContext,
        _instance: &InstanceView,
        _inputs: &Json,
    ) -> Result<Created, OpError> {
        Err(OpError::RequiresReplace("mock".into()))
    }
}

fn mock_registry(graph: &Graph) -> (Registry, Arc<Mutex<Vec<String>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let mut registry = Registry::new();
    for def in &graph.nodes {
        if registry.contains(&def.type_id) {
            continue;
        }
        let ty = def.type_id.to_string();
        let mut extra = BTreeMap::new();
        if ty.ends_with("google_cloud_run_v2_service") {
            extra.insert("uri", json!("https://horei-abc.a.run.app"));
        }
        if ty.ends_with("google_artifact_registry_repository") {
            extra.insert(
                "name",
                json!("projects/proj/locations/asia-northeast1/repositories/horei"),
            );
        }
        if ty.ends_with("google_site_verification_token") {
            extra.insert("token", json!("google-site-verification=abc"));
        }
        if ty == "horei:pushed_image" {
            extra.insert("tagged", json!("host/proj/horei/server:tag"));
            extra.insert("reference", json!("host/proj/horei/server@sha256:abc"));
        }
        registry
            .register_untyped(
                def.type_id.clone(),
                Mock {
                    log: log.clone(),
                    extra,
                },
            )
            .unwrap();
    }
    (registry, log)
}

fn quiet() -> Options {
    Options {
        log: Log::silent(),
        ..Options::default()
    }
}

fn position(log: &[String], entry: &str) -> usize {
    log.iter()
        .position(|l| l == entry)
        .unwrap_or_else(|| panic!("{entry} not in {log:?}"))
}

#[tokio::test]
async fn apis_repository_image_service_in_order_and_torn_down_in_reverse() {
    let graph = graph::graph(&cfg(
        "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-horei-image.tar.gz",
    ));
    let (registry, log) = mock_registry(&graph);
    let (state, result) = adastra::apply_with(&graph, State::new(), &registry, &quiet())
        .await
        .into_parts();
    result.unwrap();
    let created = std::mem::take(&mut *log.lock().unwrap());
    let at = |id: adastra::NodeId| position(&created, &format!("create {id}"));
    let run_api = at(graph::id::apis().child("run.googleapis.com"));
    let ar_api = at(graph::id::apis().child("artifactregistry.googleapis.com"));
    assert!(ar_api < at(graph::id::repository()));
    assert!(at(graph::id::repository()) < at(graph::id::image()));
    assert!(at(graph::id::image()) < at(graph::id::service()));
    assert!(run_api < at(graph::id::service()));
    let iam_api = at(graph::id::apis().child("iam.googleapis.com"));
    assert!(iam_api < at(graph::id::run_account()));
    assert!(at(graph::id::run_account()) < at(graph::id::service()));
    // the content bucket, readable by the service before the service starts
    let storage_api = at(graph::id::apis().child("storage.googleapis.com"));
    assert!(storage_api < at(graph::id::content()));
    let reader = at(graph::id::content().child("reader"));
    assert!(at(graph::id::content()) < reader);
    assert!(at(graph::id::run_account()) < reader);
    assert!(reader < at(graph::id::service()));
    assert_eq!(created.len(), 10, "{created:?}");
    let reader = state
        .current(&graph::id::content().child("reader"))
        .unwrap();
    assert_eq!(reader.inputs["bucket"], json!("proj-content"));
    assert_eq!(reader.inputs["role"], json!("roles/storage.objectViewer"));
    assert_eq!(
        reader.inputs["member"],
        json!("serviceAccount:horei-run@proj.iam.gserviceaccount.com")
    );
    let bucket = state.current(&graph::id::content()).unwrap();
    assert_eq!(bucket.inputs["public_access_prevention"], json!("enforced"));
    let service = state.current(&graph::id::service()).unwrap();
    assert_eq!(
        service.inputs["template"][0]["containers"][0]["image"],
        json!("host/proj/horei/server@sha256:abc"),
        "the service runs the pushed digest"
    );
    assert_eq!(
        service.inputs["template"][0]["service_account"],
        json!("horei-run@proj.iam.gserviceaccount.com")
    );
    assert_eq!(
        service.inputs["template"][0]["containers"][0]["env"],
        json!([{"name": "HOREI_CONTENT", "value": "gs://proj-content"}]),
        "the service reads the content bucket"
    );

    let (state, result) = adastra::apply_with(&Graph::new(), state, &registry, &quiet())
        .await
        .into_parts();
    result.unwrap();
    let deleted = std::mem::take(&mut *log.lock().unwrap());
    let at = |id: adastra::NodeId| position(&deleted, &format!("delete {id}"));
    assert!(at(graph::id::service()) < at(graph::id::image()));
    assert!(at(graph::id::image()) < at(graph::id::repository()));
    assert!(at(graph::id::service()) < at(graph::id::run_account()));
    assert!(state.nodes.is_empty());
}

#[tokio::test]
async fn custom_domain_is_verified_before_mapping() {
    let mut c = cfg("/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-horei-image.tar.gz");
    c.domain = Some(graph::Domain {
        name: "hourei.example.com".into(),
        zone: "zone".into(),
        zone_project: "dns-proj".into(),
    });
    let graph = graph::graph(&c);
    let (registry, log) = mock_registry(&graph);
    let (state, result) = adastra::apply_with(&graph, State::new(), &registry, &quiet())
        .await
        .into_parts();
    result.unwrap();
    let created = std::mem::take(&mut *log.lock().unwrap());
    let at = |k: &str| {
        position(
            &created,
            &format!("create {}", graph::id::domain().child(k)),
        )
    };
    assert!(at("verification-token") < at("txt"));
    assert!(at("txt") < at("verification"));
    assert!(at("verification") < at("mapping"));
    assert!(at("mapping") > position(&created, &format!("create {}", graph::id::service())));
    let node = |k: &str| state.current(&graph::id::domain().child(k)).unwrap();
    assert_eq!(node("txt").inputs["project"], json!("dns-proj"));
    assert_eq!(node("txt").inputs["name"], json!("hourei.example.com."));
    assert_eq!(
        node("mapping").inputs["spec"][0]["route_name"],
        json!("horei")
    );
    assert_eq!(node("a").inputs["rrdatas"].as_array().unwrap().len(), 4);
    assert_eq!(
        node("txt").inputs["rrdatas"],
        json!(["google-site-verification=abc"])
    );
    assert_eq!(created.len(), 10 + 6, "{created:?}");

    let (state, result) = adastra::apply_with(&Graph::new(), state, &registry, &quiet())
        .await
        .into_parts();
    result.unwrap();
    let deleted = std::mem::take(&mut *log.lock().unwrap());
    let at = |k: &str| {
        position(
            &deleted,
            &format!("delete {}", graph::id::domain().child(k)),
        )
    };
    assert!(at("mapping") < at("verification"));
    assert!(at("verification") < at("txt"));
    assert!(state.nodes.is_empty());
}

#[tokio::test]
async fn sanitized_state_diffs_clean_and_shows_image_replacement() {
    let archive = "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-horei-image.tar.gz";
    let graph = graph::graph(&cfg(archive));
    let (registry, _) = mock_registry(&graph);
    let (state, result) = adastra::apply_with(&graph, State::new(), &registry, &quiet())
        .await
        .into_parts();
    result.unwrap();
    let clean = adastra::sanitize::sanitize(&state, &registry).unwrap();
    assert!(clean.is_sanitized());
    // Round trip through JSON, as the committed file does.
    let text = serde_json::to_string_pretty(&clean.to_json()).unwrap();
    let reloaded = State::from_json(serde_json::from_str(&text).unwrap()).unwrap();
    let same = adastra::diff_with(&graph, &reloaded, &registry, &quiet())
        .await
        .unwrap();
    assert!(same.is_empty(), "{same}");

    let rebuilt = graph::graph(&cfg(
        "/nix/store/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb-horei-image.tar.gz",
    ));
    let changed = adastra::diff_with(&rebuilt, &reloaded, &registry, &quiet())
        .await
        .unwrap();
    let shown = changed.to_string();
    assert!(shown.contains(&graph::id::image().to_string()), "{shown}");
    assert!(shown.contains(&graph::id::service().to_string()), "{shown}");
    assert!(
        !shown.contains(&graph::id::repository().to_string()),
        "{shown}"
    );
    let markdown = crate::github::body(&changed);
    assert!(markdown.contains("```diff\n"), "{markdown}");
    assert!(markdown.contains("\n-   "), "{markdown}");
    assert!(markdown.contains("\n+   "), "{markdown}");
    assert!(!markdown.contains("; changed:"), "{markdown}");
}

fn drv(name: &str, hash: char) -> crate::nix::Derivation {
    let h: String = std::iter::repeat_n(hash, 32).collect();
    crate::nix::Derivation {
        drv: format!("/nix/store/{h}-{name}.drv"),
        out: format!("/nix/store/{h}-{name}"),
    }
}

fn built(image: char, checks: char) -> Config {
    Config {
        image: ImageSource::Build(drv("horei-image.tar.gz", image)),
        checks: Some(drv("horei-checks", checks)),
        ..cfg("")
    }
}

/// The checks build before the image is pushed, and each rebuilds only when
/// its own derivation changes: a test-only change deploys nothing.
#[tokio::test]
async fn checks_build_before_the_push_and_only_when_changed() {
    let graph = graph::graph(&built('a', 'c'));
    let (registry, log) = mock_registry(&graph);
    let (state, result) = adastra::apply_with(&graph, State::new(), &registry, &quiet())
        .await
        .into_parts();
    result.unwrap();
    let log = log.lock().unwrap().clone();
    let at = |id: adastra::NodeId| {
        let line = format!("create {id}");
        log.iter().position(|l| *l == line).expect(&line)
    };
    assert!(at(graph::id::checks()) < at(graph::id::image()), "{log:?}");

    let tests_only =
        adastra::diff_with(&graph::graph(&built('a', 'd')), &state, &registry, &quiet())
            .await
            .unwrap()
            .to_string();
    assert!(
        tests_only.contains(&graph::id::checks().to_string()),
        "{tests_only}"
    );
    assert!(
        !tests_only.contains(&graph::id::image().to_string()),
        "{tests_only}"
    );
    assert!(
        !tests_only.contains(&graph::id::service().to_string()),
        "{tests_only}"
    );

    let new_image =
        adastra::diff_with(&graph::graph(&built('b', 'c')), &state, &registry, &quiet())
            .await
            .unwrap()
            .to_string();
    assert!(
        !new_image.contains(&graph::id::checks().to_string()),
        "{new_image}"
    );
    assert!(
        new_image.contains(&graph::id::image().to_string()),
        "{new_image}"
    );
    assert!(
        new_image.contains(&graph::id::service().to_string()),
        "{new_image}"
    );
}

/// The real resource in a dry run (`diff`) builds nothing but still knows
/// the output path, so the image tag shows in the diff.
#[tokio::test]
async fn nix_build_is_not_run_by_a_dry_run() {
    let mut graph = Graph::new();
    crate::nix::BuildNixBuild {
        id: graph::id::checks(),
        descriptor: "checks".into(),
        drv: "/nix/store/does-not-exist.drv".into(),
        out: "/nix/store/zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz-out".into(),
    }
    .build()
    .add(&mut graph);
    let mut registry = Registry::new();
    registry
        .register(crate::nix::NixBuildRegistration {})
        .unwrap();
    let report = adastra::diff_with(&graph, &State::new(), &registry, &quiet())
        .await
        .unwrap()
        .to_string();
    assert!(
        report.contains(&graph::id::checks().to_string()),
        "{report}"
    );
}

#[test]
fn image_tags_follow_the_nix_hash() {
    assert_eq!(
        crate::image::tag_for("/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-horei-image.tar.gz"),
        "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
    );
    let other = crate::image::tag_for("/tmp/some/image.tar");
    assert_eq!(other.len(), 32);
    assert_ne!(other, crate::image::tag_for("/tmp/other/image.tar"));
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn on_path(bin: &str) -> bool {
    std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).any(|d| d.join(bin).is_file()))
        .unwrap_or(false)
}

struct Child(std::process::Child);

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

async fn wait_for(url: &str) {
    let client = reqwest::Client::new();
    for _ in 0..100 {
        if client.get(url).send().await.is_ok() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("{url} never came up");
}

#[tokio::test]
async fn gcs_store_locks_revisions_and_conflicts() {
    if !on_path("fake-gcs-server") {
        eprintln!("skipping: fake-gcs-server not on PATH");
        return;
    }
    let port = free_port();
    let _server = Child(
        std::process::Command::new("fake-gcs-server")
            .args([
                "-scheme",
                "http",
                "-host",
                "127.0.0.1",
                "-port",
                &port.to_string(),
                "-backend",
                "memory",
                "-public-host",
                &format!("127.0.0.1:{port}"),
            ])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    let base = format!("http://127.0.0.1:{port}");
    wait_for(&format!("{base}/storage/v1/b")).await;
    let bucket = crate::gcs::Bucket::with_endpoint(
        "state-bucket",
        adastra::gcs::GcsAuth::AccessToken("test".into()),
        &base,
    );
    let created = reqwest::Client::new()
        .post(format!("{base}/storage/v1/b?project=proj"))
        .json(&json!({"name": "state-bucket"}))
        .send()
        .await
        .unwrap();
    assert!(created.status().is_success(), "{}", created.status());
    let store = bucket.store("horei/state.json").unwrap();

    let (state, rev) = store.load().await.unwrap();
    assert!(state.nodes.is_empty());
    assert_eq!(rev.0, None);

    store.lock("run one").await.unwrap();
    let err = store.lock("run two").await.unwrap_err();
    assert!(
        matches!(err, StoreError::Locked(ref h) if h.contains("run one")),
        "{err}"
    );
    store.unlock().await.unwrap();
    store.unlock().await.unwrap();
    store.lock("run three").await.unwrap();
    store.unlock().await.unwrap();

    let mut state = State::new();
    state.alloc();
    let rev1 = store.save(&state, &rev).await.unwrap();
    assert!(rev1.0.is_some());
    let (loaded, rev_loaded) = store.load().await.unwrap();
    assert_eq!(loaded.next_instance, state.next_instance);
    assert_eq!(rev_loaded, rev1);
    // Saving on top of a stale revision is refused.
    let stale = store.save(&state, &rev).await.unwrap_err();
    assert!(matches!(stale, StoreError::Conflict), "{stale}");
    let rev2 = store.save(&state, &rev1).await.unwrap();
    assert_ne!(rev2, rev1);

    // The sanitized copy is another state object beside it.
    assert_eq!(
        crate::gcs::sanitized_key("horei/state"),
        "horei/state.sanitized"
    );
    let copy = bucket.store("horei/state.sanitized").unwrap();
    let (_, none) = copy.load().await.unwrap();
    copy.save(&state, &none).await.unwrap();
    assert_eq!(
        bucket.describe("horei/state.sanitized"),
        "gs://state-bucket/horei/state.sanitized.json"
    );
}

/// Pushes the real nix-built image (`HOREI_TEST_IMAGE`) into a throwaway
/// local registry through the resource, then drops it from the graph.
#[tokio::test]
async fn pushed_image_round_trips_through_a_local_registry() {
    let Some(archive) = std::env::var("HOREI_TEST_IMAGE")
        .ok()
        .filter(|v| !v.is_empty())
    else {
        eprintln!("skipping: HOREI_TEST_IMAGE not set (nix build .#image)");
        return;
    };
    if !on_path("registry") || !on_path("skopeo") {
        eprintln!("skipping: registry (distribution) or skopeo not on PATH");
        return;
    }
    let port = free_port();
    let dir = std::env::temp_dir().join(format!("horei-registry-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("config.yml");
    std::fs::write(
        &config,
        format!("version: 0.1\nstorage:\n  inmemory: {{}}\nhttp:\n  addr: 127.0.0.1:{port}\n"),
    )
    .unwrap();
    let _server = Child(
        std::process::Command::new("registry")
            .args(["serve", config.to_str().unwrap()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap(),
    );
    wait_for(&format!("http://127.0.0.1:{port}/v2/")).await;

    let mut registry = Registry::new();
    registry
        .register(crate::image::PushedImageRegistration { tokens: None })
        .unwrap();
    let mut graph = Graph::new();
    crate::image::BuildPushedImage {
        id: graph::id::image(),
        descriptor: "test image".into(),
        archive: archive.as_str().into(),
        drv: "".into(),
        repository: format!("127.0.0.1:{port}/horei/server").as_str().into(),
        insecure: true.into(),
    }
    .build()
    .add(&mut graph);
    let (state, result) = adastra::apply_with(&graph, State::new(), &registry, &quiet())
        .await
        .into_parts();
    result.unwrap();
    let pushed = state.current(&graph::id::image()).unwrap();
    let reference = pushed.outputs["reference"].as_str().unwrap().to_string();
    assert!(reference.contains("@sha256:"), "{reference}");
    let tags: Json = reqwest::get(format!("http://127.0.0.1:{port}/v2/horei/server/tags/list"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tags["tags"], json!([crate::image::tag_for(&archive)]));

    // Nothing to do when nothing changed; refresh sees it alive.
    let (state, result) = adastra::apply_with(&graph, state, &registry, &quiet())
        .await
        .into_parts();
    let report = result.unwrap();
    assert_eq!((report.created, report.deleted, report.updated), (0, 0, 0));
    let (state, result) = adastra::refresh_with(state, &registry, &quiet())
        .await
        .into_parts();
    result.unwrap();
    assert!(state.current(&graph::id::image()).is_some());

    // Removing it from the graph forgets it but leaves it pushed: earlier
    // revisions may still run it, and the registry's cleanup policy prunes.
    let (state, result) = adastra::apply_with(&Graph::new(), state, &registry, &quiet())
        .await
        .into_parts();
    result.unwrap();
    assert!(state.nodes.is_empty());
    let tags: Json = reqwest::get(format!("http://127.0.0.1:{port}/v2/horei/server/tags/list"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tags["tags"], json!([crate::image::tag_for(&archive)]));
    let _ = std::fs::remove_dir_all(&dir);
}
