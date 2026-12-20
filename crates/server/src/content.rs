#[cfg(test)]
mod tests;

use {
    anyhow::{
        Context,
        Result,
    },
    horei_api::Export,
    horei_eval::Facts,
    horei_site::{
        publish::{
            Manifest,
            content_key,
            self,
        },
        store::Store,
    },
    serde::Serialize,
    serde_json::Value as Json,
    std::{
        collections::{
            BTreeMap,
            HashMap,
        },
        sync::{
            Arc,
            Mutex,
            RwLock,
        },
    },
};

struct Cache {
    budget: usize,
    state: Mutex<CacheState>,
}

impl Cache {
    fn get(&self, k: &CacheKey) -> Option<Arc<Vec<u8>>> {
        let mut s = self.state.lock().expect("cache lock");
        s.tick += 1;
        let tick = s.tick;
        let e = s.entries.get_mut(k)?;
        e.1 = tick;
        return Some(e.0.clone());
    }

    fn put(&self, k: CacheKey, v: Arc<Vec<u8>>) {
        if v.len() > self.budget / 4 {
            return;
        }
        let mut s = self.state.lock().expect("cache lock");
        s.tick += 1;
        let tick = s.tick;
        s.size += v.len();
        if let Some((old, _)) = s.entries.insert(k, (v, tick)) {
            s.size -= old.len();
        }
        while s.size > self.budget {
            let Some(oldest) = s.entries.iter().min_by_key(|(_, (_, t))| *t).map(|(k, _)| k.clone()) else {
                break;
            };
            if let Some((gone, _)) = s.entries.remove(&oldest) {
                s.size -= gone.len();
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct CacheKey {
    gzip: bool,
    key: String,
    range: Option<(u64, u64)>,
}

#[derive(Default)]
struct CacheState {
    entries: HashMap<CacheKey, (Arc<Vec<u8>>, u64)>,
    size: usize,
    tick: u64,
}

pub struct Content {
    current: RwLock<Option<Arc<Version>>>,
    pub files: Files,
    status: RwLock<Status>,
}

impl Content {
    async fn check(&self) -> Result<Outcome> {
        let store = &self.files.store;
        let Some((latest, _)) = publish::latest(store).await? else {
            return Ok(Outcome::Refused(format!("nothing is published in {} yet", store.describe())));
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
                publish::version_manifest(store, id).await?
            };
            let Some(manifest) = manifest else {
                skipped.push(format!("version {id} has no manifest of its own"));
                continue;
            };
            if let Some(why) = manifest.unreadable() {
                skipped.push(format!("{why}; a deploy of hourei-web built against the matching hourei can show it"));
                continue;
            }
            let loaded: Result<Version> = async {
                let text = async |file: &str| -> Result<String> {
                    let bytes =
                        self
                            .files
                            .whole(&content_key(id, file), false)
                            .await?
                            .with_context(
                                || format!("{file} is missing (version {id} is incomplete or was pruned)"),
                            )?;
                    return String::from_utf8(bytes.to_vec()).with_context(|| format!("{file} is not UTF-8"));
                };
                let outline =
                    Export::from_json(
                        &text(horei_site::generate::OUTLINE).await?,
                    ).context(horei_site::generate::OUTLINE)?;
                let mut dirs = BTreeMap::new();
                let prefixes =
                    std::iter::once(String::new()).chain(outline.views.iter().map(|v| format!("view/{}/", v.id)));
                for prefix in prefixes {
                    let path = |file: &str| format!("{prefix}{file}");
                    let index =
                        serde_json::from_str(
                            &text(&path("index.json")).await?,
                        ).with_context(|| format!("{} is not JSON", path("index.json")))?;
                    let decls =
                        horei_search::decls::Root::from_json(
                            &text(&path(horei_search::decls::ROOT)).await?,
                        ).map_err(anyhow::Error::msg)?;
                    let search =
                        horei_search::Root::from_json(
                            &text(&path(horei_search::ROOT)).await?,
                        ).map_err(anyhow::Error::msg)?;
                    let facts =
                        horei_search::decls::facts_from_json(
                            &text(&path(horei_search::decls::FACTS)).await?,
                        ).map_err(anyhow::Error::msg)?;
                    dirs.insert(prefix.clone(), Dir {
                        prefix: prefix,
                        index: index,
                        decls: decls,
                        search: search,
                        facts: facts,
                    });
                }
                return Ok(Version {
                    manifest: manifest,
                    outline: outline,
                    dirs: dirs,
                });
            }.await;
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
            *self.current.write().expect("content lock") = Some(version);
            return Ok(Outcome::Loaded(note(&skipped)));
        }
        return Ok(
            Outcome::Refused(
                format!("no published version in {} can be shown: {}", store.describe(), skipped.join("; ")),
            ),
        );
    }

    pub fn current(&self) -> Option<Arc<Version>> {
        return self.current.read().expect("content lock").clone();
    }

    pub fn new(store: Store) -> Content {
        return Content {
            files: Files {
                store: store,
                cache: Cache {
                    budget: 32 << 20,
                    state: Mutex::new(CacheState::default()),
                },
                tool_calls: tokio::sync::Semaphore::new(4),
            },
            current: RwLock::new(None),
            status: RwLock::new(Status {
                error: Some("the server is still loading the content; reload in a few seconds".to_string()),
                ..Status::default()
            }),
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
                let why = format!("reading {}: {e:#}", self.files.store.describe());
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
        let outcome = match self.files.store.check_readable().await {
            Ok(()) => self.check().await,
            Err(e) => Err(e),
        };
        self.record(&outcome);
        return outcome.map(|_| ());
    }

    pub fn status(&self) -> Status {
        return self.status.read().expect("status lock").clone();
    }
}

pub struct Dir {
    pub decls: horei_search::decls::Root,
    pub facts: Facts,
    pub index: Json,
    pub prefix: String,
    pub search: horei_search::Root,
}

pub struct Files {
    cache: Cache,
    pub store: Store,
    pub tool_calls: tokio::sync::Semaphore,
}

impl Files {
    pub async fn range(&self, key: &str, start: u64, end: u64) -> Result<Option<Arc<Vec<u8>>>> {
        let k = CacheKey {
            key: key.to_string(),
            range: Some((start, end)),
            gzip: false,
        };
        if let Some(hit) = self.cache.get(&k) {
            return Ok(Some(hit));
        }
        let Some(bytes) = self.store.get_range(key, start, end).await? else {
            return Ok(None);
        };
        let bytes = Arc::new(bytes);
        self.cache.put(k, bytes.clone());
        return Ok(Some(bytes));
    }

    pub async fn whole(&self, key: &str, gzip: bool) -> Result<Option<Arc<Vec<u8>>>> {
        let k = CacheKey {
            key: key.to_string(),
            range: None,
            gzip: gzip,
        };
        if let Some(hit) = self.cache.get(&k) {
            return Ok(Some(hit));
        }
        let bytes = if gzip {
            let Some(plain) = Box::pin(self.whole(key, false)).await? else {
                return Ok(None);
            };

            use std::io::Write;

            let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            e.write_all(&plain).expect("writing to memory");
            Arc::new(e.finish().expect("writing to memory"))
        } else {
            let Some((plain, _)) = self.store.get(key).await? else {
                return Ok(None);
            };
            Arc::new(plain)
        };
        self.cache.put(k, bytes.clone());
        return Ok(Some(bytes));
    }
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
    pub dirs: BTreeMap<String, Dir>,
    pub manifest: Manifest,
    pub outline: Export,
}

impl Version {
    pub fn base(&self) -> &Dir {
        return &self.dirs[""];
    }

    pub fn key(&self, file: &str) -> String {
        return content_key(&self.manifest.id, file);
    }
}
