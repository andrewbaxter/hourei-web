//! The state bucket. State, lock and the sanitized copy go through adastra's GCS
//! store (generation-conditional writes, a lock object); this module only names
//! the objects. `HOREI_GCS_ENDPOINT` points everything at another server (tests).
use {
    adastra::gcs::{
        GcsAuth,
        GcsStore,
    },
    anyhow::{
        Result,
        anyhow,
    },
};

#[derive(Clone)]
pub struct Bucket {
    pub name: String,
    endpoint: String,
    auth: GcsAuth,
}

impl Bucket {
    pub fn with_endpoint(name: &str, auth: GcsAuth, endpoint: &str) -> Bucket {
        return Bucket {
            name: name.into(),
            endpoint: endpoint.trim_end_matches('/').into(),
            auth: auth,
        };
    }

    /// The store for `key` (`a/b/c`, adastra adds `.json`; a trailing `.json` is
    /// accepted and dropped).
    pub fn store(&self, key: &str) -> Result<GcsStore> {
        let key = key.strip_suffix(".json").unwrap_or(key);
        return Ok(
            GcsStore::new(self.auth.clone(), &self.name, key.split('/'))
                .map_err(|e| anyhow!("{e}"))?
                .with_endpoint(&self.endpoint),
        );
    }

    pub fn describe(&self, key: &str) -> String {
        let key = key.strip_suffix(".json").unwrap_or(key);
        format!("gs://{}/{key}.json", self.name)
    }
}

/// Where the sanitized copy of `key` goes: `<key>.sanitized`.
pub fn sanitized_key(key: &str) -> String {
    format!("{}.sanitized", key.strip_suffix(".json").unwrap_or(key))
}
