//! A container image pushed to a registry, as an adastra resource.
//!
//! The input is a docker archive built by nix (`.#image`), whose store path
//! changes whenever the image content does, so a new build replaces the
//! pushed image and the Cloud Run service picks up the digest. Given the
//! archive's derivation, creating the resource builds it first, so the image
//! is built only when it changed and only where it is pushed.
//! Pushing and inspecting go through `skopeo`, which must be on PATH.
//! Deleting forgets the image without removing it (see `delete`).

use crate::auth::Tokens;
use adastra::{resource, Field, OpError, TypedCreated};
use std::sync::Arc;
use tokio::process::Command;

resource! {
    #[type_id = "horei:pushed_image"]
    pub PushedImage;

    #[derive(Clone, Default)]
    registration {
        /// Bearer token source for the registry; `None` for anonymous
        /// (local test registries).
        pub tokens: Option<Arc<Tokens>>,
    }

    #[derive(Debug, PartialEq)]
    inputs {
        /// Docker archive (tar, optionally gzipped) to push.
        #[replace] archive: String,
        /// Derivation that builds `archive`; empty when it already exists.
        #[serde(default)] #[replace] drv: String,
        /// Repository to push into, without a tag: `REGION-docker.pkg.dev/PROJECT/REPO/NAME`.
        #[replace] repository: String,
        /// Plain HTTP registry without certificates (tests only).
        #[serde(default)] #[replace] insecure: bool,
    }

    #[derive(Debug, PartialEq)]
    outputs {
        /// `repository:tag`, the mutable name.
        tagged: String,
        /// `repository@sha256:…`, what the service runs.
        reference: String,
    }

    async fn create(ctx, inputs) {
        let tag = tag_for(&inputs.archive);
        let tagged = format!("{}:{tag}", inputs.repository);
        let reference = ctx.unless_dry(async {
            if !inputs.drv.is_empty() {
                crate::nix::realise(&inputs.drv).await?;
            }
            let mut args = vec!["copy".to_string(), "--insecure-policy".into()];
            args.extend(self.auth_flags("--dest-", inputs.insecure).await?);
            args.push(format!("docker-archive:{}", inputs.archive));
            args.push(format!("docker://{tagged}"));
            skopeo(&args).await?;
            let digest = self.digest(&tagged, inputs.insecure).await?;
            Ok(format!("{}@{digest}", inputs.repository))
        }).await?;
        Ok(TypedCreated::new(PushedImageOutputFields {
            tagged: Field::lit(&tagged),
            reference,
        }))
    }

    async fn delete(_ctx, _instance, _params) {
        // Deliberately leaves the image in the registry: earlier Cloud Run
        // revisions still name it by digest, so deleting it would break
        // rollback, and Artifact Registry refuses to delete tagged manifests
        // anyway. The repository's cleanup policy prunes old versions, and
        // destroying the repository removes the rest.
        Ok(())
    }

    async fn fetch(_ctx, instance) {
        let digest = self.digest(&instance.outputs.tagged, instance.inputs.insecure).await?;
        Ok(PushedImageOutputs {
            tagged: instance.outputs.tagged.clone(),
            reference: format!("{}@{digest}", instance.inputs.repository),
        })
    }

    async fn import(_ctx, _id) {
        Err(OpError::Unsupported("pushed images are rebuilt, not imported".into()))
    }

    async fn refresh(_ctx, instance) {
        match self.digest(&instance.outputs.tagged, instance.inputs.insecure).await {
            Ok(digest) => {
                let mut outputs = instance.outputs.clone();
                outputs.reference = format!("{}@{digest}", instance.inputs.repository);
                Ok(Some(adastra::TypedObserved::new(instance.inputs.clone(), outputs)))
            }
            Err(e) if e.contains("manifest unknown") || e.contains("not found") => Ok(None),
            Err(e) => Err(OpError::failed(e)),
        }
    }

    async fn update(_ctx, _instance, _inputs) {
        Err(OpError::RequiresReplace("a pushed image is immutable".into()))
    }
}

impl PushedImageRegistration {
    /// TLS and credential flags; `copy` names the destination side
    /// (`--dest-`), the single-image commands use the bare names (`--`).
    async fn auth_flags(&self, prefix: &str, insecure: bool) -> Result<Vec<String>, OpError> {
        let mut flags = Vec::new();
        if insecure {
            flags.push(format!("{prefix}tls-verify=false"));
        }
        if let Some(t) = &self.tokens {
            let token = t
                .token()
                .await
                .map_err(|e| OpError::failed(e.to_string()))?;
            flags.push(format!("{prefix}creds"));
            flags.push(format!("oauth2accesstoken:{token}"));
        }
        Ok(flags)
    }

    async fn digest(&self, tagged: &str, insecure: bool) -> Result<String, String> {
        let mut args = vec![
            "inspect".to_string(),
            "--format".into(),
            "{{.Digest}}".into(),
        ];
        args.extend(
            self.auth_flags("--", insecure)
                .await
                .map_err(|e| e.to_string())?,
        );
        args.push(format!("docker://{tagged}"));
        let out = skopeo(&args).await?;
        let digest = out.trim();
        if !digest.starts_with("sha256:") {
            return Err(format!("skopeo inspect returned no digest: {out}"));
        }
        Ok(digest.to_string())
    }
}

/// Tag derived from the archive path: the nix store hash when it is one,
/// otherwise a hash of the path. Stable per content, short enough to read.
pub fn tag_for(archive: &str) -> String {
    let base = std::path::Path::new(archive)
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_default();
    if archive.starts_with("/nix/store/") {
        if let Some(hash) = base.split('-').next().filter(|h| h.len() == 32) {
            return hash.to_string();
        }
    }
    use sha2::Digest;
    let h = sha2::Sha256::digest(archive.as_bytes());
    h.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

async fn skopeo(args: &[String]) -> Result<String, String> {
    // skopeo unpacks archives under /var/tmp by default, which sandboxes lack.
    let tmp = std::env::temp_dir();
    let out = Command::new("skopeo")
        .arg("--tmpdir")
        .arg(&tmp)
        .args(args)
        .output()
        .await
        .map_err(|e| format!("running skopeo: {e} (is it on PATH?)"))?;
    if !out.status.success() {
        let shown: Vec<&str> = args
            .iter()
            .map(|a| {
                if a.starts_with("oauth2accesstoken:") {
                    "oauth2accesstoken:…"
                } else {
                    a.as_str()
                }
            })
            .collect();
        return Err(format!(
            "skopeo {} failed ({}): {}",
            shown.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}
