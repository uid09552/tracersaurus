//! The dependency graph against a real Postgres, as the application role
//! (task T6.3, REQ-DEP-006): traversal, cycles, diamonds, the depth and node
//! caps, and tenant isolation, plus a latency check on generated data.

mod common;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant, UNIX_EPOCH},
};

use diesel::sql_query;
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependencies::{Dependencies, DependencyQuery, Target, TargetInput},
    dependency_graph::{DependencyGraphs, Graph, GraphError, GraphNode, node_id_of_version},
    packages::Packages,
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    services::{ServiceRecord, ServiceRepository},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{Role, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgDependencyRepository, PgGraphRepository, PgPackageRepository, PgProjectRepository,
    PgServiceRepository, PgTenantRepository, PgVersionRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const AT: u64 = 1_800_000_000_000_000;

struct Fixture {
    db: TestDb,
    deps: Dependencies,
    graphs: DependencyGraphs,
    acme: AuthContext,
    globex: AuthContext,
    versions: PgVersionRepository,
    services: PgServiceRepository,
    project: String,
    service: String,
}

fn actor() -> Actor {
    Actor {
        kind: ActorKind::User,
        id: "u-1".to_owned(),
        display_name: "Release Manager".to_owned(),
    }
}

fn context(tenant: TenantId, name: &str) -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: tenant,
        tenant: TenantName::new(name)?,
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
        api_key_id: None,
    })
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 8,
        connect_timeout: Duration::from_secs(2),
    })?;
    let tenants = PgTenantRepository::new(pool.clone());
    let mut ids = Vec::new();
    for name in ["acme", "globex"] {
        let created = tenants
            .create(&NewTenant {
                name: TenantName::new(name)?,
                display_name: None,
            })
            .await
            .map_err(|e| format!("{e:?}"))?;
        ids.push(created.id);
    }
    let globex = ids.pop().ok_or("no tenant")?;
    let acme = ids.pop().ok_or("no tenant")?;
    let project = PgProjectRepository::new(pool.clone())
        .create(
            &acme,
            ProjectRecord {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: vec!["dev".to_owned()],
                actor: actor(),
                at: UNIX_EPOCH + Duration::from_micros(AT),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .project
        .id;
    let services = PgServiceRepository::new(pool.clone());
    let service = services
        .create(
            &acme,
            ServiceRecord {
                project_id: project.clone(),
                name: "shop".to_owned(),
                description: None,
                purl: None,
                tags: BTreeMap::new(),
                version_rule: None,
                actor: actor(),
                at: UNIX_EPOCH + Duration::from_micros(AT),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .id;
    Ok(Fixture {
        deps: Dependencies::new(
            Arc::new(PgDependencyRepository::new(pool.clone())),
            Packages::new(Arc::new(PgPackageRepository::new(pool.clone()))),
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_micros(AT))),
            Arc::new(TracingAuditLog),
        ),
        graphs: DependencyGraphs::new(Arc::new(PgGraphRepository::new(pool.clone()))),
        versions: PgVersionRepository::new(pool),
        services,
        project,
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        service,
        db,
    })
}

impl Fixture {
    async fn version(&self, name: &str) -> Result<String, Box<dyn std::error::Error>> {
        Ok(self
            .versions
            .create(
                &self.acme.tenant_id,
                VersionRecord {
                    service_id: self.service.clone(),
                    version: name.to_owned(),
                    sort: sort_key(name),
                    release_notes: None,
                    tags: BTreeMap::new(),
                    actor: actor(),
                    at: UNIX_EPOCH + Duration::from_micros(AT),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?
            .id)
    }

    /// A service of the tenant with a purl, and one version of it.
    async fn first_party(
        &self,
        name: &str,
        purl: &str,
        version: &str,
    ) -> Result<(String, String), Box<dyn std::error::Error>> {
        let service = self
            .services
            .create(
                &self.acme.tenant_id,
                ServiceRecord {
                    project_id: self.project.clone(),
                    name: name.to_owned(),
                    description: None,
                    purl: Some(purl.to_owned()),
                    tags: BTreeMap::new(),
                    version_rule: None,
                    actor: actor(),
                    at: UNIX_EPOCH + Duration::from_micros(AT),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?
            .id;
        let id = self
            .versions
            .create(
                &self.acme.tenant_id,
                VersionRecord {
                    service_id: service.clone(),
                    version: version.to_owned(),
                    sort: sort_key(version),
                    release_notes: None,
                    tags: BTreeMap::new(),
                    actor: actor(),
                    at: UNIX_EPOCH + Duration::from_micros(AT),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?
            .id;
        Ok((service, id))
    }

    async fn depend_on_package(&self, from: &str, purl: &str) -> TestResult {
        self.deps
            .add(
                &self.acme,
                from,
                TargetInput::Package {
                    purl: purl.to_owned(),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    }

    async fn link(&self, from: &str, to: &str) -> TestResult {
        self.deps
            .add(
                &self.acme,
                from,
                TargetInput::ServiceVersion { id: to.to_owned() },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        Ok(())
    }

    async fn graph(
        &self,
        root: &str,
        depth: u32,
        nodes: u32,
    ) -> Result<Graph, Box<dyn std::error::Error>> {
        Ok(self
            .graphs
            .get(&self.acme, root, depth, nodes)
            .await
            .map_err(|e| format!("{e:?}"))?)
    }
}

fn ids(graph: &Graph) -> Vec<String> {
    graph.nodes.iter().map(GraphNode::node_id).collect()
}

#[tokio::test]
async fn a_chain_with_a_package_leaf_comes_back_breadth_first() -> TestResult {
    let f = fixture().await?;
    let (a, b, c) = (
        f.version("1.0.0").await?,
        f.version("2.0.0").await?,
        f.version("3.0.0").await?,
    );
    f.link(&a, &b).await?;
    f.link(&b, &c).await?;
    f.deps
        .add(
            &f.acme,
            &b,
            TargetInput::Package {
                purl: "pkg:npm/lodash@4.17.21".to_owned(),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let graph = f.graph(&a, 5, 100).await?;
    assert_eq!(graph.root_id, node_id_of_version(&a));
    assert!(!graph.truncated);
    assert_eq!(graph.nodes.len(), 4);
    assert_eq!(
        ids(&graph)[..2],
        [node_id_of_version(&a), node_id_of_version(&b)]
    );
    assert!(graph.nodes.iter().any(|n| matches!(n, GraphNode::Package { name, version, .. } if name == "lodash" && version.as_deref() == Some("4.17.21"))));
    assert_eq!(graph.edges.len(), 3);
    f.db.drop().await
}

#[tokio::test]
async fn a_cycle_ends_and_is_reported_once() -> TestResult {
    let f = fixture().await?;
    let (a, b, c) = (
        f.version("1.0.0").await?,
        f.version("2.0.0").await?,
        f.version("3.0.0").await?,
    );
    f.link(&a, &b).await?;
    f.link(&b, &c).await?;
    f.link(&c, &a).await?;
    let graph = f.graph(&a, 10, 100).await?;
    assert_eq!(graph.nodes.len(), 3);
    assert_eq!(
        graph.edges.len(),
        3,
        "the edge back to the root is there once"
    );
    assert!(!graph.truncated, "a cycle is not a cut");
    f.db.drop().await
}

#[tokio::test]
async fn a_diamond_lists_the_shared_node_and_its_edges_once() -> TestResult {
    let f = fixture().await?;
    let (a, b, c, d) = (
        f.version("1.0.0").await?,
        f.version("2.0.0").await?,
        f.version("3.0.0").await?,
        f.version("4.0.0").await?,
    );
    for (from, to) in [(&a, &b), (&a, &c), (&b, &d), (&c, &d)] {
        f.link(from, to).await?;
    }
    let graph = f.graph(&a, 5, 100).await?;
    assert_eq!((graph.nodes.len(), graph.edges.len()), (4, 4));
    f.db.drop().await
}

#[tokio::test]
async fn the_depth_cap_cuts_and_says_so_only_when_something_was_cut() -> TestResult {
    let f = fixture().await?;
    let (a, b, c) = (
        f.version("1.0.0").await?,
        f.version("2.0.0").await?,
        f.version("3.0.0").await?,
    );
    f.link(&a, &b).await?;
    f.link(&b, &c).await?;
    let cut = f.graph(&a, 1, 100).await?;
    assert_eq!(cut.nodes.len(), 2);
    assert!(cut.truncated);
    assert_eq!(cut.depth, 1);
    let exact = f.graph(&a, 2, 100).await?;
    assert_eq!(exact.nodes.len(), 3);
    assert!(!exact.truncated, "depth 2 reaches the end of the chain");
    f.db.drop().await
}

#[tokio::test]
async fn the_node_cap_cuts_and_keeps_only_edges_between_kept_nodes() -> TestResult {
    let f = fixture().await?;
    let root = f.version("1.0.0").await?;
    for n in 2..=6 {
        let child = f.version(&format!("{n}.0.0")).await?;
        f.link(&root, &child).await?;
    }
    let graph = f.graph(&root, 3, 3).await?;
    assert_eq!(graph.nodes.len(), 3);
    assert!(graph.truncated);
    assert_eq!(graph.edges.len(), 2);
    let kept = ids(&graph);
    assert!(
        graph
            .edges
            .iter()
            .all(|(from, to)| kept.contains(from) && kept.contains(to))
    );
    f.db.drop().await
}

#[tokio::test]
async fn unknown_and_foreign_roots_are_not_found() -> TestResult {
    let f = fixture().await?;
    let a = f.version("1.0.0").await?;
    let missing = "99999999-9999-4999-8999-999999999999";
    assert_eq!(
        f.graphs.get(&f.acme, missing, 3, 10).await.err(),
        Some(GraphError::NotFound)
    );
    assert_eq!(
        f.graphs.get(&f.acme, "nope", 3, 10).await.err(),
        Some(GraphError::NotFound)
    );
    assert_eq!(
        f.graphs.get(&f.globex, &a, 3, 10).await.err(),
        Some(GraphError::NotFound)
    );
    f.db.drop().await
}

#[tokio::test]
async fn five_thousand_nodes_come_back_fast() -> TestResult {
    let f = fixture().await?;
    let root = f.version("0.0.1").await?;
    let mut owner = f.db.owner().await?;
    // 6,000 generated versions in a wide tree below the root.
    sql_query(format!(
        "INSERT INTO service_versions (id, tenant_id, project_id, service_id, version, sort_parseable, sort_key, created_by_kind, created_by_id, created_by_name) \
         SELECT ('00000000-0000-4000-8000-' || lpad(g::text, 12, '0'))::uuid, s.tenant_id, s.project_id, s.id, 'g' || g, false, 'g' || g, 'user', 'u', 'u' \
         FROM services s, generate_series(1, 6000) g WHERE s.id = '{}'",
        f.service
    ))
    .execute(&mut owner)
    .await?;
    // Each version depends on up to 8 others: parent of g<n> is g<(n-2)/8+1>.
    sql_query(
        "INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, created_by_kind, created_by_id, created_by_name) \
         SELECT v.tenant_id, p.id, v.id, 'manual', 'user', 'u', 'u' \
         FROM service_versions v JOIN service_versions p ON p.version = 'g' || (((substr(v.version, 2)::int - 2) / 8) + 1) \
         WHERE v.version ~ '^g[0-9]+$' AND substr(v.version, 2)::int >= 2 AND p.version ~ '^g[0-9]+$'",
    )
    .execute(&mut owner)
    .await?;
    sql_query(format!(
        "INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, created_by_kind, created_by_id, created_by_name) \
         SELECT tenant_id, '{root}', id, 'manual', 'user', 'u', 'u' FROM service_versions WHERE version = 'g1'"
    ))
    .execute(&mut owner)
    .await?;
    let started = Instant::now();
    let graph = f.graph(&root, 10, 5000).await?;
    let took = started.elapsed();
    assert_eq!(graph.nodes.len(), 5000);
    assert!(graph.truncated);
    assert!(took < Duration::from_secs(2), "took {took:?}");
    f.db.drop().await
}

const AUTH: &str = "pkg:generic/acme/auth";

#[tokio::test]
async fn a_package_matching_a_service_version_resolves_and_the_walk_goes_on() -> TestResult {
    let f = fixture().await?;
    let root = f.version("3.5.0").await?;
    let (_, auth) = f.first_party("auth", AUTH, "2.1.0").await?;
    f.depend_on_package(&root, "pkg:generic/acme/auth@2.1.0")
        .await?;
    f.depend_on_package(&auth, "pkg:npm/jsonwebtoken@9.0.2")
        .await?;

    let graph = f.graph(&root, 5, 100).await?;
    // The package is replaced by the service version, which has its own links.
    assert!(graph.nodes.iter().any(|n| matches!(n, GraphNode::ServiceVersion { id, version, .. } if *id == auth && version == "2.1.0")));
    assert!(
        !graph
            .nodes
            .iter()
            .any(|n| matches!(n, GraphNode::Package { name, .. } if name == "auth"))
    );
    assert!(
        graph
            .edges
            .contains(&(node_id_of_version(&root), node_id_of_version(&auth)))
    );
    assert!(graph.nodes.iter().any(|n| matches!(n, GraphNode::Package { name, version, .. } if name == "jsonwebtoken" && version.as_deref() == Some("9.0.2"))));
    f.db.drop().await
}

#[tokio::test]
async fn a_package_without_a_matching_version_or_with_two_services_is_unresolved() -> TestResult {
    let f = fixture().await?;
    let root = f.version("3.5.0").await?;
    f.first_party("auth", AUTH, "2.1.0").await?;
    f.depend_on_package(&root, "pkg:generic/acme/auth@9.9.9")
        .await?;
    f.depend_on_package(&root, "pkg:npm/lodash@4.17.21").await?;
    let unresolved = |graph: &Graph, name: &str| {
        graph.nodes.iter().find_map(|n| match n {
            GraphNode::Package {
                name: n,
                unresolved,
                ..
            } if n == name => Some(*unresolved),
            _ => None,
        })
    };
    let graph = f.graph(&root, 3, 100).await?;
    assert_eq!(unresolved(&graph, "auth"), Some(true), "no such version");
    assert_eq!(unresolved(&graph, "lodash"), Some(false), "third party");

    // A second service with the same purl makes every match ambiguous.
    f.first_party("auth-clone", AUTH, "2.1.0").await?;
    f.depend_on_package(&root, "pkg:generic/acme/auth@2.1.0")
        .await?;
    let graph = f.graph(&root, 3, 100).await?;
    assert_eq!(unresolved(&graph, "auth"), Some(true));
    assert!(!graph.nodes.iter().any(|n| matches!(n, GraphNode::ServiceVersion { service_name, .. } if service_name.starts_with("auth"))));
    f.db.drop().await
}

#[tokio::test]
async fn an_archived_service_still_resolves() -> TestResult {
    let f = fixture().await?;
    let root = f.version("3.5.0").await?;
    let (service, auth) = f.first_party("auth", AUTH, "2.1.0").await?;
    let mut owner = f.db.owner().await?;
    sql_query(format!(
        "UPDATE services SET archived = true WHERE id = '{service}'"
    ))
    .execute(&mut owner)
    .await?;
    f.depend_on_package(&root, "pkg:generic/acme/auth@2.1.0")
        .await?;
    let graph = f.graph(&root, 3, 100).await?;
    assert!(
        graph
            .nodes
            .iter()
            .any(|n| matches!(n, GraphNode::ServiceVersion { id, .. } if *id == auth))
    );
    f.db.drop().await
}

fn everything() -> DependencyQuery {
    DependencyQuery {
        source: None,
        q: None,
        parent_package_id: None,
        limit: 50,
        after: None,
    }
}

#[tokio::test]
async fn the_dependency_list_shows_the_resolution_and_expands_into_the_service_version()
-> TestResult {
    let f = fixture().await?;
    let root = f.version("3.5.0").await?;
    let (_, auth) = f.first_party("auth", AUTH, "2.1.0").await?;
    f.depend_on_package(&root, "pkg:generic/acme/auth@2.1.0")
        .await?;
    f.depend_on_package(&root, "pkg:generic/acme/auth@9.9.9")
        .await?;
    f.depend_on_package(&root, "pkg:npm/lodash@4.17.21").await?;
    f.depend_on_package(&auth, "pkg:npm/jsonwebtoken@9.0.2")
        .await?;

    let items = f
        .deps
        .list(&f.acme, &root, everything())
        .await
        .map_err(|e| format!("{e:?}"))?;
    let find = |name: &str, version: &str| {
        items.iter().find(|i| {
            matches!(&i.target, Target::Package { name: n, version: v, .. }
                if n == name && v.as_deref() == Some(version))
        })
    };
    let resolved = find("auth", "2.1.0").ok_or("no auth 2.1.0")?;
    let Target::Package {
        id: package,
        resolved_service_version_id,
        unresolved,
        ..
    } = &resolved.target
    else {
        return Err("not a package".into());
    };
    assert_eq!(resolved_service_version_id.as_deref(), Some(auth.as_str()));
    assert!(!unresolved);
    assert!(
        resolved.has_children,
        "the service version has dependencies"
    );

    let missing = find("auth", "9.9.9").ok_or("no auth 9.9.9")?;
    assert!(matches!(
        &missing.target,
        Target::Package {
            unresolved: true,
            resolved_service_version_id: None,
            ..
        }
    ));
    assert!(!missing.has_children);
    let third_party = find("lodash", "4.17.21").ok_or("no lodash")?;
    assert!(matches!(
        &third_party.target,
        Target::Package {
            unresolved: false,
            resolved_service_version_id: None,
            ..
        }
    ));

    // Expanding the resolved package gives the dependencies of the service version.
    let below = f
        .deps
        .list(
            &f.acme,
            &root,
            DependencyQuery {
                parent_package_id: Some(package.clone()),
                ..everything()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(below.len(), 1);
    assert!(matches!(&below[0].target, Target::Package { name, .. } if name == "jsonwebtoken"));
    f.db.drop().await
}
