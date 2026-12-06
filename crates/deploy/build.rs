//! Generates typed adastra node builders for the Google Terraform provider
//! resources the deployment uses. The provider binary comes from
//! `$HOREI_PROVIDERS/google` (nix: `nix-build -A providers`; default.nix sets the
//! variable for every build) or `deploy/providers/google` for plain cargo.

use std::path::PathBuf;

fn main() {
    println!("cargo::rerun-if-env-changed=HOREI_PROVIDERS");
    let dir = std::env::var_os("HOREI_PROVIDERS")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../deploy/providers")
        });
    let dir = dir.canonicalize().unwrap_or(dir);
    println!("cargo::rustc-env=HOREI_PROVIDERS_BUILD={}", dir.display());
    exterra_adastra::generate(
        &dir.join("google"),
        "google",
        &[
            "google_project_service",
            "google_artifact_registry_repository",
            "google_cloud_run_v2_service",
            "google_service_account",
            "data.google_site_verification_token",
            "google_site_verification_web_resource",
            "google_dns_record_set",
            "google_cloud_run_domain_mapping",
            "google_storage_bucket",
            "google_storage_bucket_iam_member",
        ],
    )
    .unwrap_or_else(|e| panic!("generating Google provider bindings: {e}"));
}
