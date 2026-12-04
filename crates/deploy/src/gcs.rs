//! adastra state in a Google Cloud Storage bucket, through the JSON API.
//!
//! The object generation is the revision: saves are conditional on it, so two
//! runs cannot overwrite each other, and the lock is an object created with
//! `ifGenerationMatch=0`, so only one run holds it. `HOREI_GCS_ENDPOINT`
//! points the store at a local fake server for tests (no auth is sent then).

use crate::auth::Tokens;
use adastra::error::ApplyError;
use adastra::state::State;
use adastra::store::{Revision, StateStore, StoreError};
use anyhow::{anyhow, Result};
use reqwest::{Method, StatusCode};
use std::sync::Arc;

pub struct GcsStore {
    base: String,
    bucket: String,
    key: String,
    tokens: Option<Arc<Tokens>>,
    client: reqwest::Client,
}

fn storage(e: impl std::fmt::Display) -> StoreError {
    StoreError::Storage(e.to_string())
}

fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl GcsStore {
    pub fn new(bucket: &str, key: &str, tokens: Option<Arc<Tokens>>) -> GcsStore {
        let base = std::env::var("HOREI_GCS_ENDPOINT")
            .ok()
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "https://storage.googleapis.com".into());
        Self::with_endpoint(&base, bucket, key, tokens)
    }

    pub fn with_endpoint(
        base: &str,
        bucket: &str,
        key: &str,
        tokens: Option<Arc<Tokens>>,
    ) -> GcsStore {
        GcsStore {
            base: base.trim_end_matches('/').to_string(),
            bucket: bucket.into(),
            key: key.into(),
            tokens,
            client: reqwest::Client::new(),
        }
    }

    pub fn describe(&self) -> String {
        format!("gs://{}/{}", self.bucket, self.key)
    }

    /// Where the sanitized copy goes: next to the state, `<key>.sanitized.json`.
    pub fn sanitized_key(&self) -> String {
        format!(
            "{}.sanitized.json",
            self.key.strip_suffix(".json").unwrap_or(&self.key)
        )
    }

    fn lock_key(&self) -> String {
        format!("{}.lock", self.key)
    }

    async fn request(&self, method: Method, url: String) -> Result<reqwest::RequestBuilder> {
        let mut r = self.client.request(method, url);
        if let Some(t) = &self.tokens {
            r = r.bearer_auth(t.token().await?);
        }
        Ok(r)
    }

    fn object_url(&self, name: &str) -> String {
        format!(
            "{}/storage/v1/b/{}/o/{}",
            self.base,
            encode(&self.bucket),
            encode(name)
        )
    }

    /// Current generation of an object, `None` when it does not exist.
    async fn generation(&self, name: &str) -> Result<Option<String>> {
        let r = self
            .request(Method::GET, self.object_url(name))
            .await?
            .send()
            .await?;
        match r.status() {
            StatusCode::NOT_FOUND => Ok(None),
            s if s.is_success() => {
                let v: serde_json::Value = r.json().await?;
                Ok(v.get("generation")
                    .and_then(|g| g.as_str())
                    .map(str::to_string))
            }
            s => Err(anyhow!(
                "{name}: {s}: {}",
                r.text().await.unwrap_or_default()
            )),
        }
    }

    async fn read(&self, name: &str, generation: Option<&str>) -> Result<Option<Vec<u8>>> {
        let mut url = format!("{}?alt=media", self.object_url(name));
        if let Some(g) = generation {
            url.push_str(&format!("&generation={g}"));
        }
        let r = self.request(Method::GET, url).await?.send().await?;
        match r.status() {
            StatusCode::NOT_FOUND => Ok(None),
            s if s.is_success() => Ok(Some(r.bytes().await?.to_vec())),
            s => Err(anyhow!(
                "{name}: {s}: {}",
                r.text().await.unwrap_or_default()
            )),
        }
    }

    /// Upload; `if_generation` of `Some("0")` means "only if absent". Returns
    /// the new generation, or `None` when the precondition failed.
    async fn write(
        &self,
        name: &str,
        bytes: Vec<u8>,
        if_generation: Option<&str>,
    ) -> Result<Option<String>> {
        let mut url = format!(
            "{}/upload/storage/v1/b/{}/o?uploadType=media&name={}",
            self.base,
            encode(&self.bucket),
            encode(name)
        );
        if let Some(g) = if_generation {
            url.push_str(&format!("&ifGenerationMatch={g}"));
        }
        let r = self
            .request(Method::POST, url)
            .await?
            .header("Content-Type", "application/json")
            .body(bytes)
            .send()
            .await?;
        match r.status() {
            StatusCode::PRECONDITION_FAILED => Ok(None),
            s if s.is_success() => {
                let v: serde_json::Value = r.json().await?;
                Ok(Some(
                    v.get("generation")
                        .and_then(|g| g.as_str())
                        .unwrap_or("")
                        .to_string(),
                ))
            }
            s => Err(anyhow!(
                "{name}: {s}: {}",
                r.text().await.unwrap_or_default()
            )),
        }
    }

    async fn remove(&self, name: &str) -> Result<()> {
        let r = self
            .request(Method::DELETE, self.object_url(name))
            .await?
            .send()
            .await?;
        match r.status() {
            StatusCode::NOT_FOUND => Ok(()),
            s if s.is_success() => Ok(()),
            s => Err(anyhow!(
                "{name}: {s}: {}",
                r.text().await.unwrap_or_default()
            )),
        }
    }

    /// Unconditional write of a sibling object (the sanitized copy).
    pub async fn put(&self, name: &str, bytes: Vec<u8>) -> Result<()> {
        self.write(name, bytes, None).await.map(|_| ())
    }

    /// Create the bucket if it is missing: uniform access, versioning on, so
    /// every state revision is kept.
    pub async fn ensure_bucket(&self, project: &str, location: &str) -> Result<bool> {
        let url = format!("{}/storage/v1/b/{}", self.base, encode(&self.bucket));
        let r = self.request(Method::GET, url).await?.send().await?;
        if r.status().is_success() {
            return Ok(false);
        }
        if r.status() != StatusCode::NOT_FOUND {
            return Err(anyhow!(
                "checking bucket {}: {}: {}",
                self.bucket,
                r.status(),
                r.text().await.unwrap_or_default()
            ));
        }
        let url = format!("{}/storage/v1/b?project={}", self.base, encode(project));
        let r = self
            .request(Method::POST, url)
            .await?
            .json(&serde_json::json!({
                "name": self.bucket,
                "location": location,
                "iamConfiguration": {"uniformBucketLevelAccess": {"enabled": true}},
                "versioning": {"enabled": true},
            }))
            .send()
            .await?;
        if !r.status().is_success() {
            return Err(anyhow!(
                "creating bucket {}: {}: {}",
                self.bucket,
                r.status(),
                r.text().await.unwrap_or_default()
            ));
        }
        Ok(true)
    }
}

impl StateStore for GcsStore {
    async fn load(&self) -> Result<(State, Revision), StoreError> {
        let generation = self.generation(&self.key).await.map_err(storage)?;
        let Some(generation) = generation else {
            return Ok((State::new(), Revision(None)));
        };
        let bytes = self
            .read(&self.key, Some(&generation))
            .await
            .map_err(storage)?
            .ok_or_else(|| storage("state object vanished while loading"))?;
        let json: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|e| StoreError::Corrupt(ApplyError::Corrupt(e.to_string())))?;
        let state = State::from_json(json).map_err(StoreError::Corrupt)?;
        Ok((state, Revision(Some(generation))))
    }

    async fn lock(&self, holder: &str) -> Result<(), StoreError> {
        let written = self
            .write(&self.lock_key(), holder.as_bytes().to_vec(), Some("0"))
            .await
            .map_err(storage)?;
        if written.is_some() {
            return Ok(());
        }
        let held = self
            .read(&self.lock_key(), None)
            .await
            .ok()
            .flatten()
            .map(|b| String::from_utf8_lossy(&b).to_string())
            .unwrap_or_default();
        Err(StoreError::Locked(format!(
            "gs://{}/{}: {held}",
            self.bucket,
            self.lock_key()
        )))
    }

    async fn save(&self, state: &State, revision: &Revision) -> Result<Revision, StoreError> {
        let mut bytes = serde_json::to_vec_pretty(&state.to_json()).map_err(storage)?;
        bytes.push(b'\n');
        let expected = revision.0.as_deref().unwrap_or("0");
        match self
            .write(&self.key, bytes, Some(expected))
            .await
            .map_err(storage)?
        {
            Some(g) => Ok(Revision(Some(g))),
            None => Err(StoreError::Conflict),
        }
    }

    async fn unlock(&self) -> Result<(), StoreError> {
        self.remove(&self.lock_key()).await.map_err(storage)
    }
}
