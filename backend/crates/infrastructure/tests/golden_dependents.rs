//! The golden dependents answers (`tests/golden/v1/expected/dependents.json`)
//! against a real Postgres (task T8.2, REQ-PKG-003 and REQ-DEP-007).
//! A small replay of the dataset's project, service, version, dependency,
//! stage event and SBOM steps stands in for the full loader of T0.11.

mod common;

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use diesel::sql_query;
use diesel_async::RunQueryDsl;
use serde_json::Value;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependencies::{Dependencies, TargetInput},
    dependency_graph::{DependencyGraphs, GraphNode},
    dependents::{DependentError, DependentQuery, Dependents},
    packages::Packages,
    ports::Clock,
    projects::{NewProject, Projects},
    sboms::{CYCLONEDX, SPDX, SbomFormat, SbomHeader, Sboms},
    services::{NewService, Services},
    stage_events::{NewStageEvent, StageEvents},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionPut, Versions},
};
use tracersaurus_domain::{EventKind, Role, TenantName, parse_rfc3339, rfc3339};
use tracersaurus_infrastructure::{
    PgDependencyRepository, PgDependentRepository, PgGraphRepository, PgPackageRepository,
    PgProjectRepository, PgSbomRepository, PgServiceRepository, PgStageEventRepository,
    PgTenantRepository, PgVersionRepository, SbomWorker, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The time of the step being replayed.
struct StepClock(AtomicU64);

impl Clock for StepClock {
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_micros(self.0.load(Ordering::SeqCst))
    }
}

const DATASET: &str = include_str!("../../../../tests/golden/v1/dataset.json");
const EXPECTED: &str = include_str!("../../../../tests/golden/v1/expected/dependents.json");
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
async fn the_dependents_match_the_golden_answers() -> TestResult {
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
    let clock = Arc::new(StepClock(AtomicU64::new(0)));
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
    let events = StageEvents::new(
        Arc::new(PgStageEventRepository::new(pool.clone())),
        clock.clone(),
        Arc::new(TracingAuditLog),
    );
    let worker = SbomWorker::new(pool.clone());
    let mut ids: HashMap<String, String> = HashMap::new();
    for step in dataset["steps"].as_array().ok_or("steps")? {
        let at = parse_rfc3339(text(step, "at")?).ok_or("bad step time")?;
        clock.0.store(
            u64::try_from(at.duration_since(UNIX_EPOCH)?.as_micros())?,
            Ordering::SeqCst,
        );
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
                let project = text(step, "ref")?.to_owned();
                for stage in &created.stages {
                    ids.insert(format!("{project}/{}", stage.name), stage.id.clone());
                }
                ids.insert(project, created.project.id);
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
            "recordStageEvent" => {
                let version = ids
                    .get(text(step, "serviceVersion")?)
                    .ok_or("version ref")?;
                let stage = ids.get(text(body, "stage")?).ok_or("stage ref")?;
                let recorded = events
                    .record(
                        who,
                        version,
                        Some(text(step, "idempotencyKey")?),
                        NewStageEvent {
                            stage_id: stage.clone(),
                            kind: EventKind::parse(text(body, "kind")?).ok_or("kind")?,
                            planned_date: body["plannedDate"].as_str().map(str::to_owned),
                            actual_at: body["actualAt"].as_str().map(str::to_owned),
                            reason: body["reason"].as_str().map(str::to_owned),
                            supersedes: body["supersedes"]
                                .as_str()
                                .map(|r| ids.get(r).cloned().ok_or("event ref"))
                                .transpose()?,
                        },
                    )
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                ids.insert(text(step, "ref")?.to_owned(), recorded.event.id);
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

    let dependents = Dependents::new(
        Arc::new(PgDependentRepository::new(pool.clone())),
        Arc::new(StageEvents::new(
            Arc::new(PgStageEventRepository::new(pool.clone())),
            clock.clone(),
            Arc::new(TracingAuditLog),
        )),
    );
    let by_id: HashMap<&String, &String> = ids.iter().map(|(r, id)| (id, r)).collect();
    let tenant_of = |caller: &str| callers.get(caller).map(|c| c.tenant_id.to_string());
    for case in expected["cases"].as_array().ok_or("cases")? {
        let id = text(case, "id")?;
        let who = callers.get(text(case, "as")?).ok_or("caller")?;
        let params = &case["params"];
        let query = DependentQuery {
            transitive: params["transitive"].as_bool().unwrap_or(false),
            project_id: None,
            stage_id: params["stage"]
                .as_str()
                .map(|r| ids.get(r).cloned().ok_or("stage ref"))
                .transpose()?,
            include_archived: true,
            limit: 100,
            after: None,
            as_of: None,
        };
        let result = if let Some(key) = params["package"].as_str() {
            let tenant = tenant_of(text(case, "as")?).ok_or("tenant")?;
            let mut owner = db.owner().await?;
            #[derive(diesel::QueryableByName)]
            struct Found {
                #[diesel(sql_type = diesel::sql_types::Text)]
                id: String,
            }
            let found: Vec<Found> = sql_query(format!(
                "SELECT id::text AS id FROM packages WHERE tenant_id = '{tenant}' AND key = '{key}'"
            ))
            .load(&mut owner)
            .await?;
            let Some(package) = found.first() else {
                assert!(
                    case["expect"]["items"]
                        .as_array()
                        .is_some_and(Vec::is_empty),
                    "{id}: no such package"
                );
                continue;
            };
            dependents.of_package(who, &package.id, query).await
        } else {
            let version = ids
                .get(text(params, "serviceVersion")?)
                .ok_or("version ref")?;
            dependents.of_service_version(who, version, query).await
        };
        let page = match result {
            Ok(page) => page,
            Err(DependentError::NotFound) => {
                assert!(
                    case["expect"]["items"]
                        .as_array()
                        .is_some_and(Vec::is_empty),
                    "{id}"
                );
                continue;
            }
            Err(e) => return Err(format!("{id}: {e:?}").into()),
        };
        let want = case["expect"]["items"].as_array().ok_or("items")?;
        let mut got: Vec<String> = page
            .items
            .iter()
            .map(|i| {
                by_id
                    .get(&i.row.service_version_id)
                    .map_or_else(|| "?".to_owned(), |r| (*r).clone())
            })
            .collect();
        let mut wanted: Vec<String> = want
            .iter()
            .map(|w| Ok(text(w, "serviceVersion")?.to_owned()))
            .collect::<Result<_, Box<dyn std::error::Error>>>()?;
        got.sort();
        wanted.sort();
        assert_eq!(got, wanted, "{id}: dependents");
        let compare = text(case, "compare").unwrap_or("");
        if !compare.contains("fields as listed") {
            continue;
        }
        for w in want {
            let name = text(w, "serviceVersion")?;
            let item = page
                .items
                .iter()
                .find(|i| {
                    by_id
                        .get(&i.row.service_version_id)
                        .is_some_and(|r| r.as_str() == name)
                })
                .ok_or("item")?;
            let ctx = format!("{id}: {name}");
            if let Some(project) = w["projectName"].as_str() {
                assert_eq!(item.row.project_name, project, "{ctx}: projectName");
            }
            if let Some(direct) = w["direct"].as_bool() {
                assert_eq!(item.row.direct, direct, "{ctx}: direct");
            }
            if let Some(path) = w["path"].as_array() {
                let want_path: Vec<&str> = path.iter().filter_map(Value::as_str).collect();
                assert_eq!(item.row.path, want_path, "{ctx}: path");
            }
            let released = item.released_at.map(rfc3339);
            if let Some(at) = w["releasedAt"].as_str() {
                assert_eq!(released.as_deref(), Some(at), "{ctx}: releasedAt");
            } else if compare.contains("absent means absent") {
                assert_eq!(released, None, "{ctx}: releasedAt must be absent");
            }
        }
    }

    // Property: the reverse lookup is the inverse of the forward graph. A package is in
    // the graph below a service version exactly when that version is one of its dependents.
    let graphs = DependencyGraphs::new(Arc::new(PgGraphRepository::new(pool.clone())));
    let alice = callers.get("alice").ok_or("alice")?;
    let versions: Vec<(&String, &String)> =
        ids.iter().filter(|(r, _)| r.starts_with("sv.")).collect();
    let mut forward: HashMap<String, Vec<String>> = HashMap::new();
    for (_, version) in &versions {
        let graph = graphs
            .get(alice, version, 10, 5000)
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert!(!graph.truncated);
        for node in &graph.nodes {
            if let GraphNode::Package { id, .. } = node {
                forward
                    .entry(id.clone())
                    .or_default()
                    .push((*version).clone());
            }
        }
    }
    assert!(forward.len() >= 5, "the dataset has packages");
    for (package, mut below) in forward {
        let page = dependents
            .of_package(
                alice,
                &package,
                DependentQuery {
                    transitive: true,
                    project_id: None,
                    stage_id: None,
                    include_archived: true,
                    limit: 100,
                    after: None,
                    as_of: None,
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        let mut found: Vec<String> = page
            .items
            .iter()
            .map(|i| i.row.service_version_id.clone())
            .collect();
        below.sort();
        found.sort();
        assert_eq!(found, below, "package {package}");
    }
    db.drop().await?;
    Ok(())
}
