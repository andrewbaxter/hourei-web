//! Nix builds as part of the deployment.
//!
//! `default.nix` is instantiated when the graph is built (`nix-instantiate`, no
//! building), which gives each artifact's derivation and output path. The
//! derivation is an input of the resource that needs it, so the graph sees a
//! change exactly when the build would produce something new, and `diff` needs no
//! build at all. Building (`nix-store --realise`) happens when the resource is
//! created.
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

/// One instantiated attribute of `default.nix`.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Derivation {
    /// `/nix/store/…drv`, the recipe.
    pub drv: String,
    /// `/nix/store/…`, what building it produces.
    pub out: String,
}

/// Instantiate attribute `attr` of the Nix file (or directory holding
/// `default.nix`) at `nix`: its derivation, and the output path building it gives.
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

/// Build a derivation (a no-op when its output is already in the store or a
/// substituter has it). Build logs go to stderr.
pub async fn realise(drv: &str) -> Result<(), OpError> {
    let status =
        Command::new("nix-store")
            .args(["--realise", drv])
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

// Something nix builds that the deployment waits for, without using its output:
// the checks, so a failing test stops the deploy.
resource!{
    #[type_id = "horei:nix_build"] pub NixBuild;
    #[derive(Clone, Default)]
    registration {}
    #[derive(Debug, PartialEq)]
    inputs {
        /// The derivation to build.
        #[replace]
        drv: String,
        /// Its output path, known from evaluation.
        #[replace]
        out: String,
    }
    #[derive(Debug, PartialEq)]
    outputs {
        /// The output path, once built.
        path: String,
    }
    async fn create(ctx, inputs) {
        ctx.unless_dry(realise(&inputs.drv)).await?;
        Ok(TypedCreated::new(NixBuildOutputFields { path: Field::lit(&inputs.out), }))
    }
    async fn delete(_ctx, _instance, _params) {
        // Store paths are garbage collected, not deleted.
        Ok(())
    }
    async fn fetch(_ctx, instance) {
        Ok(instance.outputs.clone())
    }
    async fn import(_ctx, _id) {
        Err(OpError::Unsupported("builds are rebuilt, not imported".into()))
    }
    async fn refresh(_ctx, instance) {
        // A build stays done: the same derivation builds the same thing, so its absence
        // from this machine's store is not drift.
        Ok(Some(adastra::TypedObserved::new(instance.inputs.clone(), instance.outputs.clone())))
    }
    async fn update(_ctx, _instance, _inputs) {
        Err(OpError::RequiresReplace("a build is immutable".into()))
    }
}
