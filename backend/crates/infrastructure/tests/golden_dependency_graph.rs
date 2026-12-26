//! The golden dependency-graph answers (`tests/golden/v1/expected/dependency-graph.json`)
//! against a real Postgres (tasks T6.3 and T6.4, REQ-DEP-006 and REQ-DEP-007).
//! A small replay of the dataset's project, service, version, dependency and
//! SBOM steps stands in for the full loader of T0.11; stage events and rules do
//! not change the graph and are skipped.

mod common;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use diesel::sql_query;
use diesel_async::RunQueryDsl;
use serde_json::Value;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependencies::{Dependencies, TargetInput},
    dependency_graph::{DependencyGraphs, GraphError, GraphNode},
    packages::Packages,
    ports::FixedClock,
    projects::{NewProject, Projects},
    sboms::{CYCLONEDX, SPDX, SbomFormat, SbomHeader, Sboms},
    services::{NewService, Services},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionPut, Versions},
};
use tracersaurus_domain::{Role, TenantName};
use tracersaurus_infrastructure::{
    PgDependencyRepository, PgGraphRepository, PgPackageRepository, PgProjectRepository,
    PgSbomRepository, PgServiceRepository, PgTenantRepository, PgVersionRepository, SbomWorker,
    TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const DATASET: &str = include_str!("../../../../tests/golden/v1/dataset.json");
const EXPECTED: &str = include_str!("../../../../tests/golden/v1/expected/dependency-graph.json");
const SBOMS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../tests/golden/v1/");

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, Box<dyn std::error::Error>> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("missing {key} in {value}").into())
}

/// The quoted value after `"key":`, found without parsing (one fixture is broken on purpose).
fn field(bytes: &[u8], key: &str) -> Option<String> {
    let text = std::str::from_utf8(bytes).ok()?;
    let rest = &text[text.find(&format!("\"{key}\""))? + key.len() + 2..];
    let rest = rest
        .trim_start()
        .strip_prefix(':')?
        .trim_start()
        .strip_prefix('"')?;
    Some(rest[..rest.find('"')?].to_owned())
}

fn header(bytes: &[u8]) -> Result<SbomHeader, String> {
    if let Some(spec_version) = field(bytes, "specVersion") {
        Ok(SbomHeader {
            format: SbomFormat::Cyclonedx,
            spec_version,
        })
    } else {
        field(bytes, "spdxVersion")
            .map(|spec_version| SbomHeader {
                format: SbomFormat::Spdx,
                spec_version,
            })
            .ok_or_else(|| "no format".to_owned())
    }
}

#[tokio::test]
async fn the_graph_matches_the_golden_answers() -> TestResult {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 8,
        connect_timeout: Duration::from_secs(2),
    })?;
    let dataset: Value = serde_json::from_str(DATASET)?;
    let expected: Value = serde_json::from_str(EXPECTED)?;
    // The worker's login role may claim jobs of every tenant.
    let mut owner = db.owner().await?;
    sql_query(format!("GRANT tracersaurus_worker TO app_{}", db.name))
        .execute(&mut owner)
        .await?;

    // Tenants and callers.
    let tenants = PgTenantRepository::new(pool.clone());
    let mut tenant_ids = HashMap::new();
    for tenant in dataset["tenants"].as_array().ok_or("tenants")? {
        let name = text(tenant, "name")?;
        let created = tenants
            .create(&NewTenant {
                name: TenantName::new(name)?,
                display_name: None,
            })
            .await
            .map_err(|e| format!("{e:?}"))?;
        tenant_ids.insert(
            text(tenant, "ref")?.to_owned(),
            (created.id, name.to_owned()),
        );
    }
    let mut callers: HashMap<String, AuthContext> = HashMap::new();
    for caller in dataset["callers"].as_array().ok_or("callers")? {
        let name = text(caller, "ref")?.to_owned();
        let (tenant_id, tenant) = tenant_ids
            .get(text(caller, "tenant")?)
            .ok_or("tenant")?
            .clone();
        let api_key = caller["auth"] == "apiKey";
        callers.insert(
            name.clone(),
            AuthContext {
                method: if api_key {
                    AuthMethod::ApiKey
                } else {
                    AuthMethod::Jwt
                },
                tenant_id,
                tenant: TenantName::new(&tenant)?,
                user_id: format!("user-{}", caller["owner"].as_str().unwrap_or(&name)),
                subject: name.clone(),
                display_name: name.clone(),
                role: if caller["role"] == "viewer" {
                    Role::Viewer
                } else {
                    Role::User
                },
                api_key_id: api_key.then(|| name.clone()),
            },
        );
    }

    // Replay.
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    let projects = Projects::new(
        Arc::new(PgProjectRepository::new(pool.clone())),
        clock.clone(),
        Arc::new(TracingAuditLog),
    );
    let services = Services::new(
        Arc::new(PgServiceRepository::new(pool.clone())),
        clock.clone(),
        Arc::new(TracingAuditLog),
    );
    let versions = Versions::new(
        Arc::new(PgVersionRepository::new(pool.clone())),
        clock.clone(),
        Arc::new(TracingAuditLog),
    );
    let dependencies = Dependencies::new(
        Arc::new(PgDependencyRepository::new(pool.clone())),
        Packages::new(Arc::new(PgPackageRepository::new(pool.clone()))),
        clock.clone(),
        Arc::new(TracingAuditLog),
    );
    let sboms = Sboms::new(
        Arc::new(PgSbomRepository::new(pool.clone())),
        Arc::new(TracingAuditLog),
    );
    let worker = SbomWorker::new(pool.clone());
    let mut ids: HashMap<String, String> = HashMap::new();
    for step in dataset["steps"].as_array().ok_or("steps")? {
        let who = callers.get(text(step, "as")?).ok_or("caller")?;
        let body = &step["body"];
        match text(step, "op")? {
            "createProject" => {
                let created = projects
                    .create(
                        who,
                        NewProject {
                            name: text(body, "name")?.to_owned(),
                            description: None,
                            labels: Vec::new(),
                            stages: body["stages"].as_array().map(|l| {
                                l.iter()
                                    .filter_map(|v| v.as_str().map(str::to_owned))
                                    .collect()
                            }),
                        },
                    )
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                ids.insert(text(step, "ref")?.to_owned(), created.project.id);
            }
            "createService" => {
                let project = ids.get(text(step, "project")?).ok_or("project ref")?;
                let service = services
                    .create(
                        who,
                        project,
                        NewService {
                            name: text(body, "name")?.to_owned(),
                            description: None,
                            purl: body["purl"].as_str().map(str::to_owned),
                            tags: BTreeMap::new(),
                            version_rule: None,
                        },
                    )
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                ids.insert(text(step, "ref")?.to_owned(), service.id);
            }
            "putServiceVersion" => {
                let service = ids.get(text(step, "service")?).ok_or("service ref")?;
                let (version, _) = versions
                    .put(
                        who,
                        service,
                        text(step, "version")?,
                        None,
                        VersionPut {
                            release_notes: None,
                            tags: None,
                        },
                    )
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                ids.insert(text(step, "ref")?.to_owned(), version.id);
            }
            "addDependency" => {
                let from = ids
                    .get(text(step, "serviceVersion")?)
                    .ok_or("version ref")?;
                let target = &body["target"];
                let target = if target["kind"] == "package" {
                    TargetInput::Package {
                        purl: text(target, "purl")?.to_owned(),
                    }
                } else {
                    TargetInput::ServiceVersion {
                        id: ids
                            .get(text(target, "serviceVersion")?)
                            .ok_or("target ref")?
                            .clone(),
                    }
                };
                dependencies
                    .add(who, from, target)
                    .await
                    .map_err(|e| format!("{e:?}"))?;
            }
            "uploadSbom" => {
                let version = ids
                    .get(text(step, "serviceVersion")?)
                    .ok_or("version ref")?;
                let bytes = std::fs::read(format!("{SBOMS}{}", text(step, "file")?))?;
                let media = if text(step, "contentType")?.contains("spdx") {
                    SPDX
                } else {
                    CYCLONEDX
                };
                let (item, _) = sboms
                    .upload(who, version, media, bytes, header)
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                ids.insert(text(step, "ref")?.to_owned(), item.id);
                if step["thenParse"] == true {
                    while worker.run_once().await? {}
                }
            }
            _ => {}
        }
    }

    let graphs = DependencyGraphs::new(Arc::new(PgGraphRepository::new(pool.clone())));
    let by_id: HashMap<&String, &String> = ids.iter().map(|(r, id)| (id, r)).collect();
    for case in expected["cases"].as_array().ok_or("cases")? {
        let id = text(case, "id")?;
        let who = callers.get(text(case, "as")?).ok_or("caller")?;
        let params = &case["params"];
        let root = ids
            .get(text(params, "serviceVersion")?)
            .ok_or("version ref")?;
        let depth = u32::try_from(params["depth"].as_u64().unwrap_or(3))?;
        let max_nodes = u32::try_from(params["maxNodes"].as_u64().unwrap_or(1000))?;
        let result = graphs.get(who, root, depth, max_nodes).await;
        if case["expect"]["status"] == 404 {
            assert_eq!(result.err(), Some(GraphError::NotFound), "{id}");
            continue;
        }
        let graph = result.map_err(|e| format!("{id}: {e:?}"))?;
        let expect = &case["expect"];
        assert_eq!(
            Some(graph.truncated),
            expect["truncated"].as_bool(),
            "{id}: truncated"
        );
        // Service versions are named by their ref, packages by their key.
        let name_of = |node: &GraphNode| match node {
            GraphNode::ServiceVersion { id, .. } => by_id
                .get(id)
                .map_or_else(|| format!("?{id}"), |r| (*r).clone()),
            GraphNode::Package { key, .. } => key.clone(),
        };
        let names: HashMap<String, String> = graph
            .nodes
            .iter()
            .map(|n| (n.node_id(), name_of(n)))
            .collect();
        if let Some(count) = expect["nodeCount"].as_u64() {
            assert_eq!(u64::try_from(graph.nodes.len())?, count, "{id}: node count");
            for want in expect["nodesInclude"].as_array().ok_or("nodesInclude")? {
                assert!(
                    names.values().any(|n| Some(n.as_str()) == want.as_str()),
                    "{id}: {want}"
                );
            }
            continue;
        }
        let got_nodes: BTreeSet<String> = names.values().cloned().collect();
        let want_nodes: BTreeSet<String> = expect["nodes"]
            .as_array()
            .ok_or("nodes")?
            .iter()
            .filter_map(|n| n.as_str().map(str::to_owned))
            .collect();
        assert_eq!(got_nodes, want_nodes, "{id}: nodes");
        let got_edges: BTreeSet<(String, String)> = graph
            .edges
            .iter()
            .map(|(a, b)| (names[a].clone(), names[b].clone()))
            .collect();
        let want_edges: BTreeSet<(String, String)> = expect["edges"]
            .as_array()
            .ok_or("edges")?
            .iter()
            .map(|e| Ok((text(e, "from")?.to_owned(), text(e, "to")?.to_owned())))
            .collect::<Result<_, Box<dyn std::error::Error>>>()?;
        assert_eq!(got_edges, want_edges, "{id}: edges");
    }
    db.drop().await?;
    Ok(())
}
