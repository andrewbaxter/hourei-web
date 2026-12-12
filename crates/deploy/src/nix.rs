use {
    adastra::{
        Field,
        OpError,
        TypedCreated,
        resource,
    },
    serde::Deserialize,
    std::process::Stdio,
    tokio::process::Command,
};

resource!{
    #[type_id = "horei:nix_build"] pub NixBuild;
    #[derive(Clone, Default)]
    registration {}
    #[derive(Debug, PartialEq)]
    inputs {
        #[replace]
        drv: String,
        #[replace]
        out: String,
    }
    #[derive(Debug, PartialEq)]
    outputs { path: String, }
    async fn create(ctx, inputs) {
        ctx.unless_dry(realise(&inputs.drv)).await?;
        Ok(TypedCreated::new(NixBuildOutputFields { path: Field::lit(&inputs.out), }))
    }
    async fn delete(_ctx, _instance, _params) {
        Ok(())
    }
    async fn fetch(_ctx, instance) {
        Ok(instance.outputs.clone())
    }
    async fn import(_ctx, _id) {
        Err(OpError::Unsupported("builds are rebuilt, not imported".into()))
    }
    async fn refresh(_ctx, instance) {
        Ok(Some(adastra::TypedObserved::new(instance.inputs.clone(), instance.outputs.clone())))
    }
    async fn update(_ctx, _instance, _inputs) {
        Err(OpError::RequiresReplace("a build is immutable".into()))
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Derivation {
    pub drv: String,
    pub out: String,
}

pub async fn eval(nix: &str, attr: &str) -> anyhow::Result<Derivation> {
    let run = |program: &'static str, args: Vec<String>| async move {
        let out =
            Command::new(program)
                .args(&args)
                .stderr(Stdio::inherit())
                .output()
                .await
                .map_err(|e| anyhow::anyhow!("running {program}: {e} (is nix on PATH?)"))?;
        if !out.status.success() {
            anyhow::bail!("{program} {} failed ({})", args.join(" "), out.status);
        }
        let text = String::from_utf8(out.stdout).map_err(|e| anyhow::anyhow!("{program} printed non-UTF-8: {e}"))?;
        let mut lines = text.lines();
        return match (lines.next(), lines.next()) {
            (Some(path), None) if path.starts_with('/') => Ok(path.to_string()),
            _ => anyhow::bail!("{program} {}: expected one store path, got {text:?}", args.join(" ")),
        };
    };
    let drv = run("nix-instantiate", vec![nix.into(), "-A".into(), attr.into()]).await?;
    let out = run("nix-store", vec!["--query".into(), "--outputs".into(), drv.clone()]).await?;
    return Ok(Derivation {
        drv: drv,
        out: out,
    });
}

/// Builds quietly (-Q): build logs are long (every crate, every test), and a
/// failing build still prints its last log-lines lines and how to get the rest.
pub async fn realise(drv: &str) -> Result<(), OpError> {
    let status =
        Command::new("nix-store")
            .args(["--realise", "--no-build-output", drv])
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .status()
            .await
            .map_err(|e| OpError::failed(format!("running nix-store: {e} (is nix on PATH?)")))?;
    if !status.success() {
        return Err(OpError::failed(format!("building {drv} failed ({status})")));
    }
    return Ok(());
}
