use {
    adastra::{
        Field,
        OpError,
        TypedCreated,
        resource,
    },
    crate::auth::Tokens,
    std::sync::Arc,
    tokio::process::Command,
};

resource!{
    #[type_id = "horei:pushed_image"] pub PushedImage;
    #[derive(Clone, Default)] registration {
        pub tokens: Option < Arc < Tokens >>,
    }
    #[derive(Debug, PartialEq)]
    inputs {
        #[replace]
        archive: String,
        #[serde(default)]
        #[replace]
        drv: String,
        #[replace]
        repository: String,
        #[serde(default)]
        #[replace]
        insecure: bool,
    }
    #[derive(Debug, PartialEq)]
    outputs {
        tagged: String,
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
            return Ok(format!("{}@{digest}", inputs.repository));
        }).await?;
        Ok(TypedCreated::new(PushedImageOutputFields {
            tagged: Field::lit(&tagged),
            reference: reference,
        }))
    }
    async fn delete(_ctx, _instance, _params) {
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
    async fn auth_flags(&self, prefix: &str, insecure: bool) -> Result<Vec<String>, OpError> {
        let mut flags = Vec::new();
        if insecure {
            flags.push(format!("{prefix}tls-verify=false"));
        }
        if let Some(t) = &self.tokens {
            let token = t.0.clone();
            flags.push(format!("{prefix}creds"));
            flags.push(format!("oauth2accesstoken:{token}"));
        }
        return Ok(flags);
    }

    async fn digest(&self, tagged: &str, insecure: bool) -> Result<String, String> {
        let mut args = vec!["inspect".to_string(), "--format".into(), "{{.Digest}}".into()];
        args.extend(self.auth_flags("--", insecure).await.map_err(|e| e.to_string())?);
        args.push(format!("docker://{tagged}"));
        let out = skopeo(&args).await?;
        let digest = out.trim();
        if !digest.starts_with("sha256:") {
            return Err(format!("skopeo inspect returned no digest: {out}"));
        }
        return Ok(digest.to_string());
    }
}

pub fn tag_for(archive: &str) -> String {
    let base =
        std::path::Path::new(archive).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    if archive.starts_with("/nix/store/") {
        if let Some(hash) = base.split('-').next().filter(|h| h.len() == 32) {
            return hash.to_string();
        }
    }

    use sha2::Digest;

    let h = sha2::Sha256::digest(archive.as_bytes());
    return h.iter().take(16).map(|b| format!("{b:02x}")).collect();
}

async fn skopeo(args: &[String]) -> Result<String, String> {
    let tmp = std::env::temp_dir();
    let out =
        Command::new("skopeo")
            .arg("--tmpdir")
            .arg(&tmp)
            .args(args)
            .output()
            .await
            .map_err(|e| format!("running skopeo: {e} (is it on PATH?)"))?;
    if !out.status.success() {
        let shown: Vec<&str> = args.iter().map(|a| {
            return if a.starts_with("oauth2accesstoken:") {
                "oauth2accesstoken:…"
            } else {
                a.as_str()
            };
        }).collect();
        return Err(
            format!(
                "skopeo {} failed ({}): {}",
                shown.join(" "),
                out.status,
                String::from_utf8_lossy(&out.stderr).trim()
            ),
        );
    }
    return Ok(String::from_utf8_lossy(&out.stdout).to_string());
}
