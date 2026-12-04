//! Nix builds as part of the deployment.
//!
//! The flake is evaluated when the graph is built (`nix eval`, no building),
//! which gives each artifact's derivation and output path. The derivation is
//! an input of the resource that needs it, so the graph sees a change exactly
//! when the build would produce something new, and `diff` needs no build at
//! all. Building (`nix-store --realise`) happens when the resource is created.

use adastra::{resource, Field, OpError, TypedCreated};
use serde::Deserialize;
use std::process::Stdio;
use tokio::process::Command;

/// One evaluated flake output.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Derivation {
    /// `/nix/store/…drv`, the recipe.
    pub drv: String,
    /// `/nix/store/…`, what building it produces.
    pub out: String,
}

/// Evaluate `<flake>#<attr>` (for the current system).
pub async fn eval(flake: &str, attr: &str) -> anyhow::Result<Derivation> {
    let installable = format!("{flake}#{attr}");
    let out = Command::new("nix")
        .args([
            "--extra-experimental-features",
            "nix-command flakes",
            "eval",
            "--json",
            &installable,
            "--apply",
            "d: { drv = d.drvPath; out = d.outPath; }",
        ])
        .stderr(Stdio::inherit())
        .output()
        .await
        .map_err(|e| anyhow::anyhow!("running nix: {e} (is it on PATH?)"))?;
    if !out.status.success() {
        anyhow::bail!("nix eval {installable} failed ({})", out.status);
    }
    Ok(serde_json::from_slice(&out.stdout)?)
}

/// Build a derivation (a no-op when its output is already in the store or a
/// substituter has it). Build logs go to stderr.
pub async fn realise(drv: &str) -> Result<(), OpError> {
    let status = Command::new("nix-store")
        .args(["--realise", drv])
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .status()
        .await
        .map_err(|e| OpError::failed(format!("running nix-store: {e} (is nix on PATH?)")))?;
    if !status.success() {
        return Err(OpError::failed(format!("building {drv} failed ({status})")));
    }
    Ok(())
}

// Something nix builds that the deployment waits for, without using its
// output: the flake's checks, so a failing test stops the deploy.
resource! {
    #[type_id = "horei:nix_build"]
    pub NixBuild;

    #[derive(Clone, Default)]
    registration {}

    #[derive(Debug, PartialEq)]
    inputs {
        /// The derivation to build.
        #[replace] drv: String,
        /// Its output path, known from evaluation.
        #[replace] out: String,
    }

    #[derive(Debug, PartialEq)]
    outputs {
        /// The output path, once built.
        path: String,
    }

    async fn create(ctx, inputs) {
        ctx.unless_dry(realise(&inputs.drv)).await?;
        Ok(TypedCreated::new(NixBuildOutputFields {
            path: Field::lit(&inputs.out),
        }))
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
        // A build stays done: the same derivation builds the same thing, so
        // its absence from this machine's store is not drift.
        Ok(Some(adastra::TypedObserved::new(instance.inputs.clone(), instance.outputs.clone())))
    }

    async fn update(_ctx, _instance, _inputs) {
        Err(OpError::RequiresReplace("a build is immutable".into()))
    }
}
