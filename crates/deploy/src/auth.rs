//! Google OAuth2 access tokens for the pieces that talk to Google APIs
//! directly (the state store and the image push). The Terraform provider
//! reads the same environment on its own.
//!
//! Sources, in order: `GOOGLE_OAUTH_ACCESS_TOKEN` (a ready token, e.g. from
//! `gcloud auth print-access-token` or the GitHub auth action), then a
//! service-account key from `GOOGLE_CREDENTIALS` (JSON text or a path) or
//! `GOOGLE_APPLICATION_CREDENTIALS` (a path), exchanged with a signed JWT.

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";

#[derive(Deserialize)]
struct ServiceAccount {
    client_email: String,
    private_key: String,
    #[serde(default = "default_token_uri")]
    token_uri: String,
    #[serde(default)]
    project_id: Option<String>,
}

fn default_token_uri() -> String {
    "https://oauth2.googleapis.com/token".into()
}

#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    scope: &'a str,
    aud: &'a str,
    iat: u64,
    exp: u64,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default = "default_expiry")]
    expires_in: u64,
}

fn default_expiry() -> u64 {
    3600
}

enum Source {
    Fixed(String),
    Account(ServiceAccount),
}

/// A cached access token, refreshed before it expires.
pub struct Tokens {
    source: Source,
    cached: Mutex<Option<(String, Instant)>>,
    client: reqwest::Client,
}

impl Tokens {
    /// Resolve credentials from the environment; `None` when nothing is set.
    pub fn from_env() -> Result<Option<Tokens>> {
        let var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty());
        if let Some(t) = var("GOOGLE_OAUTH_ACCESS_TOKEN") {
            return Ok(Some(Tokens::new(Source::Fixed(t))));
        }
        let text = match (
            var("GOOGLE_CREDENTIALS"),
            var("GOOGLE_APPLICATION_CREDENTIALS"),
        ) {
            (Some(c), _) if c.trim_start().starts_with('{') => c,
            (Some(p), _) | (None, Some(p)) => {
                std::fs::read_to_string(&p).with_context(|| format!("reading credentials {p}"))?
            }
            (None, None) => return Ok(None),
        };
        let account: ServiceAccount =
            serde_json::from_str(&text).context("credentials are not a service account key")?;
        Ok(Some(Tokens::new(Source::Account(account))))
    }

    fn new(source: Source) -> Tokens {
        Tokens {
            source,
            cached: Mutex::new(None),
            client: reqwest::Client::new(),
        }
    }

    /// The project the service account belongs to, if the key says.
    pub fn project(&self) -> Option<&str> {
        match &self.source {
            Source::Account(a) => a.project_id.as_deref(),
            Source::Fixed(_) => None,
        }
    }

    pub async fn token(&self) -> Result<String> {
        let account = match &self.source {
            Source::Fixed(t) => return Ok(t.clone()),
            Source::Account(a) => a,
        };
        if let Some((t, until)) = &*self.cached.lock().unwrap() {
            if *until > Instant::now() + Duration::from_secs(60) {
                return Ok(t.clone());
            }
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = jsonwebtoken::EncodingKey::from_rsa_pem(account.private_key.as_bytes())
            .context("service account private key is not RSA PEM")?;
        let jwt = jsonwebtoken::encode(
            &jsonwebtoken::Header::new(jsonwebtoken::Algorithm::RS256),
            &Claims {
                iss: &account.client_email,
                scope: SCOPE,
                aud: &account.token_uri,
                iat: now,
                exp: now + 3600,
            },
            &key,
        )
        .context("signing the token request")?;
        let response = self
            .client
            .post(&account.token_uri)
            .header("Content-Type", "application/x-www-form-urlencoded")
            // The JWT is base64url, so it needs no escaping.
            .body(format!(
                "grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={jwt}"
            ))
            .send()
            .await
            .context("requesting an access token")?;
        let status = response.status();
        let body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!("token endpoint returned {status}: {body}"));
        }
        let parsed: TokenResponse =
            serde_json::from_str(&body).context("token endpoint response")?;
        let until = Instant::now() + Duration::from_secs(parsed.expires_in);
        *self.cached.lock().unwrap() = Some((parsed.access_token.clone(), until));
        Ok(parsed.access_token)
    }
}
