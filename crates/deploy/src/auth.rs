//! Credentials. There are no service-account keys anywhere:
//!
//! * The state store is adastra's GCS store. With `GOOGLE_APPLICATION_CREDENTIALS` set
//!   (in CI, the workload identity federation file `google-github-actions/auth`
//!   writes, refreshed as needed) it uses that; otherwise `GOOGLE_OAUTH_ACCESS_TOKEN`
//!   if set; otherwise gcloud application default credentials or the metadata server.
//!
//! * The Terraform provider reads the same environment on its own.
//!
//! * Pushing the image needs a bearer token directly: `GOOGLE_OAUTH_ACCESS_TOKEN` (CI
//!   asks the auth action for one; locally `gcloud auth print-access-token`).
use {
    adastra::gcs::GcsAuth,
    anyhow::{
        Result,
        anyhow,
    },
};

const TOKEN_VAR: &str = "GOOGLE_OAUTH_ACCESS_TOKEN";

fn var(name: &str) -> Option<String> {
    return std::env::var(name).ok().filter(|v| !v.is_empty());
}

/// A bearer token for the pieces that call Google APIs themselves.
pub struct Tokens(String);

impl Tokens {
    pub fn from_env() -> Option<Tokens> {
        return var(TOKEN_VAR).map(Tokens);
    }

    pub async fn token(&self) -> Result<String> {
        return Ok(self.0.clone());
    }
}

/// How the state store authenticates.
pub fn store_auth() -> Result<GcsAuth> {
    let from_env = || GcsAuth::from_env().map_err(|e| anyhow!("Google credentials for the state store: {e}"));
    if var("GOOGLE_APPLICATION_CREDENTIALS").is_some() {
        return from_env();
    }
    return match var(TOKEN_VAR) {
        Some(t) => Ok(GcsAuth::AccessToken(t)),
        None => from_env(),
    };
}
