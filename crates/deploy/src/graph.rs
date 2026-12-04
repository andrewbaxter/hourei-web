//! The deployment graph: one Cloud Run service running `horei-server` with the
//! static explorer and the MCP endpoint, public, in one region.
//!
//! The service is public through `invoker_iam_disabled` rather than an
//! `allUsers` IAM binding: it is one resource fewer, and organizations with
//! domain-restricted sharing reject `allUsers` in policies.
//!
//! Node IDs are fixed UUIDs (adastra's recommendation): renaming a descriptor
//! never replaces a resource.

use crate::google::*;
use crate::image::BuildPushedImage;
use adastra::{EventRef, Field, Graph, Refs};

/// Image versions the registry keeps; older ones are pruned a day after upload.
pub const KEEP_IMAGES: usize = 10;

/// Everything the graph depends on that is not code: where to deploy and
/// which image to run.
#[derive(Clone, Debug)]
pub struct Config {
    pub project: String,
    pub region: String,
    /// Cloud Run service name, also the Artifact Registry repository name.
    pub name: String,
    pub image: ImageSource,
    /// Upper bound on running instances, so a traffic spike or abuse cannot
    /// run up the bill; the service still scales to zero when idle.
    pub max_instances: u32,
}

#[derive(Clone, Debug)]
pub enum ImageSource {
    /// A docker archive to push into the project's Artifact Registry.
    Archive(String),
    /// An image reference that already exists somewhere Cloud Run can pull
    /// from (testing without a registry).
    Reference(String),
}

pub mod id {
    use adastra::NodeId;

    pub fn apis() -> NodeId {
        NodeId::new("5b1fd3b0-54b6-4ad8-9d3f-3a3d9d8a40b7")
    }
    pub fn repository() -> NodeId {
        NodeId::new("c2e4ad42-9a73-4d1f-8f7f-5f3c2a9d12e0")
    }
    pub fn image() -> NodeId {
        NodeId::new("7a0b5e5c-40f7-4a6b-9a39-1f0c7e0c2d61")
    }
    pub fn service() -> NodeId {
        NodeId::new("2d6a7b9e-2c0e-4a1f-8c8d-9b0e2f5a3c44")
    }
    pub fn run_account() -> NodeId {
        NodeId::new("9c4e2b7a-1d3f-4e8a-b6c5-7f0a2d9e1b34")
    }
}

/// The runtime account's email; the service names it as a string, so the
/// graph orders the service after the account explicitly.
pub fn run_account_email(cfg: &Config) -> String {
    format!("{}-run@{}.iam.gserviceaccount.com", cfg.name, cfg.project)
}

/// The Artifact Registry Docker repository host for a region.
pub fn registry_host(region: &str) -> String {
    format!("{region}-docker.pkg.dev")
}

pub fn graph(cfg: &Config) -> Graph {
    let provider: Field<GoogleProvider> = BuildGoogleProvider {}
        .build()
        .set_project(cfg.project.as_str())
        .set_region(cfg.region.as_str())
        .into();
    let mut graph = Graph::new();

    let mut api = |service: &str| {
        BuildGoogleProjectService {
            id: id::apis().child(service),
            descriptor: format!("{service} API"),
            provider: provider.clone(),
            service: service.into(),
        }
        .build()
        .set_project(cfg.project.as_str())
        // Other things in the project may use the API; destroying this
        // deployment must not switch it off.
        .set_disable_on_destroy(false)
        .add(&mut graph)
    };
    let run_api = api("run.googleapis.com");
    let iam_api = api("iam.googleapis.com");

    let image: Field<String> = match &cfg.image {
        ImageSource::Reference(r) => r.as_str().into(),
        ImageSource::Archive(archive) => {
            let registry_api = api("artifactregistry.googleapis.com");
            let repository = BuildGoogleArtifactRegistryRepository {
                id: id::repository(),
                descriptor: "container repository".into(),
                provider: provider.clone(),
                format: "DOCKER".into(),
                repository_id: cfg.name.as_str().into(),
            }
            .build()
            .set_project(cfg.project.as_str())
            .set_location(cfg.region.as_str())
            // Replaced images are not deleted by the graph (see
            // `image.rs`); the registry prunes them, keeping the newest few
            // so earlier Cloud Run revisions stay runnable for rollback.
            .set_cleanup_policies(Field::list([
                BuildGoogleArtifactRegistryRepositoryInputsCleanupPolicies {
                    id: "keep-recent".into(),
                }
                .build()
                .set_action("KEEP")
                .set_most_recent_versions(Field::list([
                    BuildGoogleArtifactRegistryRepositoryInputsCleanupPoliciesMostRecentVersions {}
                        .build()
                        .set_keep_count(KEEP_IMAGES as f64),
                ])),
                BuildGoogleArtifactRegistryRepositoryInputsCleanupPolicies {
                    id: "delete-old".into(),
                }
                .build()
                .set_action("DELETE")
                .set_condition(Field::list([
                    BuildGoogleArtifactRegistryRepositoryInputsCleanupPoliciesCondition {}
                        .build()
                        .set_tag_state("ANY")
                        .set_older_than("86400s"),
                ])),
            ]))
            .set_cleanup_policy_dry_run(false)
            .after(EventRef::Node(registry_api.base().node.clone()))
            // The image names the repository by a string, not a reference, so
            // say explicitly that the repository outlives its images.
            .delete_after(EventRef::Delete(id::image()))
            .add(&mut graph);
            let pushed = BuildPushedImage {
                id: id::image(),
                descriptor: "server image".into(),
                archive: archive.as_str().into(),
                repository: format!(
                    "{}/{}/{}/server",
                    registry_host(&cfg.region),
                    cfg.project,
                    cfg.name
                )
                .as_str()
                .into(),
                insecure: false.into(),
            }
            .build()
            .after(EventRef::Node(repository.base().node.clone()))
            .add(&mut graph);
            pushed.reference()
        }
    };

    // The service's own identity, holding no roles, so the public service
    // can reach nothing else in the project.
    let run_account = BuildGoogleServiceAccount {
        id: id::run_account(),
        descriptor: "service runtime account".into(),
        provider: provider.clone(),
        account_id: format!("{}-run", cfg.name).as_str().into(),
    }
    .build()
    .set_project(cfg.project.as_str())
    .set_display_name("Runs the Cloud Run service")
    .after(EventRef::Node(iam_api.base().node.clone()))
    .add(&mut graph);

    BuildGoogleCloudRunV2Service {
        id: id::service(),
        descriptor: "Cloud Run service".into(),
        provider: provider.clone(),
        location: cfg.region.as_str().into(),
        name: cfg.name.as_str().into(),
        template: Field::list([BuildGoogleCloudRunV2ServiceInputsTemplate {}
            .build()
            .set_service_account(run_account_email(cfg).as_str())
            .set_scaling(Field::list([
                BuildGoogleCloudRunV2ServiceInputsTemplateScaling {}
                    .build()
                    .set_min_instance_count(0.0)
                    .set_max_instance_count(cfg.max_instances as f64),
            ]))
            .set_containers(Field::list([
                BuildGoogleCloudRunV2ServiceInputsTemplateContainers { image }
                    .build()
                    .set_ports(Field::list([
                        BuildGoogleCloudRunV2ServiceInputsTemplateContainersPorts {}
                            .build()
                            .set_container_port(8080.0),
                    ])),
            ]))]),
    }
    .build()
    .set_project(cfg.project.as_str())
    .set_ingress("INGRESS_TRAFFIC_ALL")
    .set_invoker_iam_disabled(true)
    .set_deletion_protection(false)
    .after(EventRef::Node(run_api.base().node.clone()))
    .after(EventRef::Node(run_account.base().node.clone()))
    .add(&mut graph);

    graph
}
