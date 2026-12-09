pub mod id {
    use adastra::NodeId;

    pub fn apis() -> NodeId {
        return NodeId::new("5b1fd3b0-54b6-4ad8-9d3f-3a3d9d8a40b7");
    }

    pub fn checks() -> NodeId {
        return NodeId::new("e8d1c3a5-6f2b-4b9e-8a47-0c5d3e9f1a26");
    }

    pub fn content() -> NodeId {
        return NodeId::new("3b7e5d19-8c2a-4f60-9e14-6a0d2c8b5f73");
    }

    pub fn domain() -> NodeId {
        return NodeId::new("4f6a8c2e-0b1d-4e3f-a5c7-9d2b4f6e8a10");
    }

    pub fn image() -> NodeId {
        return NodeId::new("7a0b5e5c-40f7-4a6b-9a39-1f0c7e0c2d61");
    }

    pub fn repository() -> NodeId {
        return NodeId::new("c2e4ad42-9a73-4d1f-8f7f-5f3c2a9d12e0");
    }

    pub fn run_account() -> NodeId {
        return NodeId::new("9c4e2b7a-1d3f-4e8a-b6c5-7f0a2d9e1b34");
    }

    pub fn service() -> NodeId {
        return NodeId::new("2d6a7b9e-2c0e-4a1f-8c8d-9b0e2f5a3c44");
    }
}

use {
    adastra::{
        EventRef,
        Field,
        Graph,
        NodeId,
        Refs,
    },
    crate::{
        google::*,
        image::BuildPushedImage,
        nix::{
            BuildNixBuild,
            Derivation,
        },
    },
};

#[derive(Clone, Debug)]
pub struct Config {
    pub checks: Option<Derivation>,
    pub content_bucket: String,
    pub domain: Option<Domain>,
    pub image: ImageSource,
    pub max_instances: u32,
    pub name: String,
    pub project: String,
    pub region: String,
}

#[derive(Clone, Debug)]
pub struct Domain {
    pub name: String,
    pub zone: String,
    pub zone_project: String,
}

pub fn graph(cfg: &Config) -> Graph {
    let provider: Field<GoogleProvider> =
        BuildGoogleProvider {}
            .build()
            .set_project(cfg.project.as_str())
            .set_region(cfg.region.as_str())
            .set_scopes(
                Field::list(
                    [
                        "https://www.googleapis.com/auth/cloud-platform",
                        "https://www.googleapis.com/auth/siteverification",
                        "https://www.googleapis.com/auth/userinfo.email",
                    ],
                ),
            )
            .into();
    let mut graph = Graph::new();
    let mut api = |service: &str| {
        return BuildGoogleProjectService {
            id: id::apis().child(service),
            descriptor: format!("{service} API"),
            provider: provider.clone(),
            service: service.into(),
        }.build().set_project(cfg.project.as_str()).set_disable_on_destroy(false).add(&mut graph);
    };
    let run_api = api("run.googleapis.com");
    let iam_api = api("iam.googleapis.com");
    let storage_api = api("storage.googleapis.com");
    let image: Field<String> = match &cfg.image {
        ImageSource::Reference(r) => r.as_str().into(),
        ImageSource::Build(_) | ImageSource::Archive(_) => {
            let (archive, drv) = match &cfg.image {
                ImageSource::Build(d) => (d.out.as_str(), d.drv.as_str()),
                ImageSource::Archive(a) => (a.as_str(), ""),
                ImageSource::Reference(_) => unreachable!(),
            };
            let registry_api = api("artifactregistry.googleapis.com");
            let checks = cfg.checks.as_ref().map(|c| {
                return BuildNixBuild {
                    id: id::checks(),
                    descriptor: "checks".into(),
                    drv: c.drv.as_str().into(),
                    out: c.out.as_str().into(),
                }.build().add(&mut graph);
            });
            let repository =
                BuildGoogleArtifactRegistryRepository {
                    id: id::repository(),
                    descriptor: "container repository".into(),
                    provider: provider.clone(),
                    format: "DOCKER".into(),
                    repository_id: cfg.name.as_str().into(),
                }
                    .build()
                    .set_project(cfg.project.as_str())
                    .set_location(cfg.region.as_str())
                    .set_cleanup_policies(
                        Field::list(
                            [
                                BuildGoogleArtifactRegistryRepositoryInputsCleanupPolicies { id: "keep-recent".into() }
                                    .build()
                                    .set_action("KEEP")
                                    .set_most_recent_versions(
                                        Field::list(
                                            [
                                                BuildGoogleArtifactRegistryRepositoryInputsCleanupPoliciesMostRecentVersions {}
                                                    .build()
                                                    .set_keep_count(10_f64),
                                            ],
                                        ),
                                    ),
                                BuildGoogleArtifactRegistryRepositoryInputsCleanupPolicies { id: "delete-old".into() }
                                    .build()
                                    .set_action("DELETE")
                                    .set_condition(
                                        Field::list(
                                            [
                                                BuildGoogleArtifactRegistryRepositoryInputsCleanupPoliciesCondition {}
                                                    .build()
                                                    .set_tag_state("ANY")
                                                    .set_older_than("86400s"),
                                            ],
                                        ),
                                    ),
                            ],
                        ),
                    )
                    .set_cleanup_policy_dry_run(false)
                    .after(EventRef::Node(registry_api.base().node.clone()))
                    .delete_after(EventRef::Delete(id::image()))
                    .add(&mut graph);
            let mut pushed = BuildPushedImage {
                id: id::image(),
                descriptor: "server image".into(),
                archive: archive.into(),
                drv: drv.into(),
                repository: format!("{}-docker.pkg.dev/{}/{}/server", cfg.region, cfg.project, cfg.name)
                    .as_str()
                    .into(),
                insecure: false.into(),
            }.build().after(EventRef::Node(repository.base().node.clone()));
            if let Some(c) = &checks {
                pushed = pushed.after(EventRef::Node(c.base().node.clone()));
            }
            pushed.add(&mut graph).reference()
        },
    };
    let run_account =
        BuildGoogleServiceAccount {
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
    let content =
        BuildGoogleStorageBucket {
            id: id::content(),
            descriptor: "corpus content bucket".into(),
            provider: provider.clone(),
            location: cfg.region.as_str().into(),
            name: cfg.content_bucket.as_str().into(),
        }
            .build()
            .set_project(cfg.project.as_str())
            .set_uniform_bucket_level_access(true)
            .set_public_access_prevention("enforced")
            .set_force_destroy(true)
            .after(EventRef::Node(storage_api.base().node.clone()))
            .add(&mut graph);
    let content_reader = BuildGoogleStorageBucketIamMember {
        id: id::content().child("reader"),
        descriptor: "service reads the content".into(),
        provider: provider.clone(),
        bucket: content.name(),
        role: "roles/storage.objectViewer".into(),
        member: format!("serviceAccount:{}", run_account_email(cfg)).as_str().into(),
    }.build().after(EventRef::Node(run_account.base().node.clone())).add(&mut graph);
    let service =
        BuildGoogleCloudRunV2Service {
            id: id::service(),
            descriptor: "Cloud Run service".into(),
            provider: provider.clone(),
            location: cfg.region.as_str().into(),
            name: cfg.name.as_str().into(),
            template: Field::list(
                [
                    BuildGoogleCloudRunV2ServiceInputsTemplate {}
                        .build()
                        .set_service_account(run_account_email(cfg).as_str())
                        .set_scaling(
                            Field::list(
                                [
                                    BuildGoogleCloudRunV2ServiceInputsTemplateScaling {}
                                        .build()
                                        .set_min_instance_count(0.0)
                                        .set_max_instance_count(cfg.max_instances as f64),
                                ],
                            ),
                        )
                        .set_containers(
                            Field::list(
                                [
                                    BuildGoogleCloudRunV2ServiceInputsTemplateContainers { image: image }
                                        .build()
                                        .set_env(
                                            Field::list(
                                                [
                                                    BuildGoogleCloudRunV2ServiceInputsTemplateContainersEnv {
                                                        name: "HOREI_CONTENT".into(),
                                                    }
                                                        .build()
                                                        .set_value(format!("gs://{}", cfg.content_bucket).as_str()),
                                                ],
                                            ),
                                        )
                                        .set_ports(
                                            Field::list(
                                                [
                                                    BuildGoogleCloudRunV2ServiceInputsTemplateContainersPorts {}
                                                        .build()
                                                        .set_container_port(8080.0),
                                                ],
                                            ),
                                        ),
                                ],
                            ),
                        ),
                ],
            ),
        }
            .build()
            .set_project(cfg.project.as_str())
            .set_ingress("INGRESS_TRAFFIC_ALL")
            .set_invoker_iam_disabled(true)
            .set_deletion_protection(false)
            .after(EventRef::Node(run_api.base().node.clone()))
            .after(EventRef::Node(run_account.base().node.clone()))
            .after(EventRef::Node(content_reader.base().node.clone()))
            .add(&mut graph);
    if let Some(d) = &cfg.domain {
        let fqdn = format!("{}.", d.name);
        let record =
            |graph: &mut Graph, key: &str, type_: &str, rrdatas: Field<Vec<String>>, keep_until: Option<NodeId>| {
                let mut r = BuildGoogleDnsRecordSet {
                    id: id::domain().child(key),
                    descriptor: format!("{} {type_} record", d.name),
                    provider: provider.clone(),
                    managed_zone: d.zone.as_str().into(),
                    name: fqdn.as_str().into(),
                    type_: type_.into(),
                }.build().set_project(d.zone_project.as_str()).set_ttl(300.0).set_rrdatas(rrdatas);
                if let Some(n) = keep_until {
                    r = r.delete_after(EventRef::Delete(n));
                }
                return r.add(graph);
            };
        let token = BuildDataGoogleSiteVerificationToken {
            id: id::domain().child("verification-token"),
            descriptor: format!("{} verification token", d.name),
            provider: provider.clone(),
            identifier: d.name.as_str().into(),
            type_: "INET_DOMAIN".into(),
            verification_method: "DNS_TXT".into(),
        }.build().add(&mut graph);
        let txt =
            record(
                &mut graph,
                "txt",
                "TXT",
                Field::list([token.token().required()]),
                Some(id::domain().child("verification")),
            );
        let verified =
            BuildGoogleSiteVerificationWebResource {
                id: id::domain().child("verification"),
                descriptor: format!("{} ownership", d.name),
                provider: provider.clone(),
                site: Field::list([BuildGoogleSiteVerificationWebResourceInputsSite {
                    identifier: d.name.as_str().into(),
                    type_: "INET_DOMAIN".into(),
                }.build()]),
                verification_method: "DNS_TXT".into(),
            }
                .build()
                .after(EventRef::Node(txt.base().node.clone()))
                .delete_after(EventRef::Delete(id::domain().child("mapping")))
                .add(&mut graph);
        BuildGoogleCloudRunDomainMapping {
            id: id::domain().child("mapping"),
            descriptor: format!("{} → service", d.name),
            provider: provider.clone(),
            location: cfg.region.as_str().into(),
            name: d.name.as_str().into(),
            spec: Field::list([BuildGoogleCloudRunDomainMappingInputsSpec { route_name: service.name() }.build()]),
        }
            .build()
            .set_project(cfg.project.as_str())
            .set_metadata(
                Field::list(
                    [
                        BuildGoogleCloudRunDomainMappingInputsMetadata {
                            namespace: cfg.project.as_str().into(),
                        }.build(),
                    ],
                ),
            )
            .after(EventRef::Node(verified.base().node.clone()))
            .add(&mut graph);
        let frontend_a: &[&str] = &["216.239.32.21", "216.239.34.21", "216.239.36.21", "216.239.38.21"];
        let frontend_aaaa: &[&str] =
            &["2001:4860:4802:32::15", "2001:4860:4802:34::15", "2001:4860:4802:36::15", "2001:4860:4802:38::15"];
        for (key, type_, addrs) in [("a", "A", frontend_a), ("aaaa", "AAAA", frontend_aaaa)] {
            record(&mut graph, key, type_, Field::list(addrs.iter().copied()), None);
        }
    }
    return graph;
}

#[derive(Clone, Debug)]
pub enum ImageSource {
    Archive(String),
    Build(Derivation),
    Reference(String),
}

pub fn run_account_email(cfg: &Config) -> String {
    format!("{}-run@{}.iam.gserviceaccount.com", cfg.name, cfg.project)
}
