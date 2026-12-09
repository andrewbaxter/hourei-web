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
pub const TOKEN_VAR: &str = "GOOGLE_OAUTH_ACCESS_TOKEN";

pub fn var(name: &str) -> Option<String> {
    return std::env::var(name).ok().filter(|v| !v.is_empty());
}

/// A bearer token for the pieces that call Google APIs themselves.
pub struct Tokens(pub String);
