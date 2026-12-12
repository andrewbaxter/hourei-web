#[cfg(test)]
mod tests;

use {
    anyhow::{
        Context,
        Result,
    },
    crate::mcp::Service,
    horei_api::Export,
    horei_site::{
        publish::{
            Manifest,
            self,
        },
        store::Store,
    },
    serde::Serialize,
    std::{
        collections::BTreeMap,
        sync::{
            Arc,
            Mutex,
            RwLock,
        },
    },
};

pub struct Content {
    current: RwLock<Option<Arc<Version>>>,
    recent: Mutex<Vec<Arc<Version>>>,
    status: RwLock<Status>,
    pub store: Store,
}

impl Content {
    async fn check(&self) -> Result<Outcome> {
        let Some((latest, _)) = publish::latest(&self.store).await? else {
            return Ok(Outcome::Refused(format!("nothing is published in {} yet", self.store.describe())));
        };
        let shown = self.current().map(|v| v.manifest.id.clone());
        let candidates: Vec<String> =
            std::iter::once(latest.id.clone()).chain(latest.previous.iter().cloned()).collect();
        let mut skipped: Vec<String> = Vec::new();
        let note = |skipped: &[String]| {
            return (!skipped.is_empty()).then(|| {
                format!("newer published content cannot be shown: {}", skipped.join("; "))
            });
        };
        for (i, id) in candidates.iter().enumerate() {
            if shown.as_deref() == Some(id.as_str()) {
                return Ok(Outcome::Unchanged(note(&skipped)));
            }
            let manifest = if i == 0 {
                Some(latest.clone())
            } else {
                publish::version_manifest(&self.store, id).await?
            };
            let Some(manifest) = manifest else {
                skipped.push(format!("version {id} has no manifest of its own"));
                continue;
            };
            if let Some(why) = manifest.unreadable() {
                skipped.push(format!("{why}; a deploy of hourei-web built against the newer hourei can show it"));
                continue;
            }
            let files = publish::fetch(&self.store, &manifest).await?;
            let loaded: Result<Version> = (|| {
                let service: Result<Service> = (|| {
                    let full = Export::from_json(crate::mcp::text(&files, "corpus.json")?).context("corpus.json")?;
                    let base = Export {
                        views: Vec::new(),
                        conflicts: Vec::new(),
                        ..full.clone()
                    };
                    let mut service = Service::state(base, &files, "")?;
                    for v in &full.views {
                        let export = full.view(&v.id).with_context(|| format!("view {} of corpus.json", v.id))?;
                        service
                            .views
                            .insert(v.id.clone(), Service::state(export, &files, &format!("view/{}/", v.id))?);
                    }
                    service.full = full;
                    return Ok(service);
                })();
                let service = service.with_context(|| format!("content version {} is unusable", manifest.id))?;
                let files = files.into_iter().map(|(path, bytes)| {
                    let gzip = (bytes.len() > 1024).then(|| {
                        use std::io::Write;

                        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                        e.write_all(&bytes).expect("writing to memory");
                        return e.finish().expect("writing to memory");
                    }).filter(|g| g.len() < bytes.len() / 10 * 9);
                    let etag = crate::http::etag_of(&bytes);
                    return (path, File {
                        bytes: bytes,
                        gzip: gzip,
                        etag: etag,
                    });
                }).collect();
                return Ok(Version {
                    manifest: manifest,
                    files: files,
                    service: Arc::new(service),
                });
            })();
            let version = match loaded {
                Ok(v) => Arc::new(v),
                Err(e) => {
                    skipped.push(format!("{e:#}"));
                    continue;
                },
            };
            eprintln!(
                "content: showing version {} ({}, published {})",
                version.manifest.id,
                version.manifest.source,
                version.manifest.published
            );
            *self.current.write().expect("content lock") = Some(version.clone());
            let mut recent = self.recent.lock().expect("recent lock");
            recent.insert(0, version);
            recent.truncate(3usize);
            return Ok(Outcome::Loaded(note(&skipped)));
        }
        return Ok(
            Outcome::Refused(
                format!("no published version in {} can be shown: {}", self.store.describe(), skipped.join("; ")),
            ),
        );
    }

    pub fn current(&self) -> Option<Arc<Version>> {
        return self.current.read().expect("content lock").clone();
    }

    pub fn new(store: Store) -> Content {
        return Content {
            store: store,
            current: RwLock::new(None),
            recent: Mutex::new(Vec::new()),
            status: RwLock::new(Status::default()),
        };
    }

    fn record(&self, outcome: &Result<Outcome>) {
        let mut status = self.status.write().expect("status lock");
        status.checked = Some(publish::now_rfc3339());
        match outcome {
            Ok(Outcome::Loaded(note) | Outcome::Unchanged(note)) => {
                if let Some(why) = note.as_ref().filter(|w| status.error.as_ref() != Some(w)) {
                    eprintln!("content: {why}");
                }
                status.error = note.clone();
            },
            Ok(Outcome::Refused(why)) => {
                if status.error.as_deref() != Some(why) {
                    eprintln!("content: {why}");
                }
                status.error = Some(why.clone());
            },
            Err(e) => {
                let why = format!("reading {}: {e:#}", self.store.describe());
                eprintln!("content: {why}");
                status.error = Some(why);
            },
        }
        if let Some(v) = self.current() {
            status.id = Some(v.manifest.id.clone());
            status.ir_version = Some(v.manifest.ir_version);
            status.site_version = Some(v.manifest.site_version);
            status.source = Some(v.manifest.source.clone());
            status.published = Some(v.manifest.published.clone());
        }
    }

    pub async fn refresh(&self) {
        let outcome = self.check().await;
        self.record(&outcome);
    }

    pub async fn start(&self) -> Result<()> {
        self.store.check_readable().await?;
        let outcome = self.check().await;
        self.record(&outcome);
        return outcome.map(|_| ());
    }

    pub fn status(&self) -> Status {
        return self.status.read().expect("status lock").clone();
    }

    pub fn version(&self, id: &str) -> Option<Arc<Version>> {
        return self.recent.lock().expect("recent lock").iter().find(|v| v.manifest.id == id).cloned();
    }
}

pub struct File {
    pub bytes: Vec<u8>,
    pub etag: String,
    pub gzip: Option<Vec<u8>>,
}

enum Outcome {
    Loaded(Option<String>),
    Refused(String),
    Unchanged(Option<String>),
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub checked: Option<String>,
    pub error: Option<String>,
    pub id: Option<String>,
    pub ir_version: Option<u32>,
    pub published: Option<String>,
    pub site_version: Option<u32>,
    pub source: Option<String>,
}

pub struct Version {
    pub files: BTreeMap<String, File>,
    pub manifest: Manifest,
    pub service: Arc<Service>,
}
