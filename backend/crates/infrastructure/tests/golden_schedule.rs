//! The golden schedule answers (`tests/golden/v1/expected/schedule.json`) against
//! a real Postgres (task T5.1, REQ-SCH-001 to 004). A small replay of the
//! dataset's project, service, version and stage-event steps stands in for the
//! full loader of T0.11; SBOM, dependency and stage-rule steps do not change
//! the schedule and are skipped.

mod common;

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use diesel_async::RunQueryDsl;
use serde_json::Value;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{Clock, FixedClock},
    projects::{NewProject, Projects},
    schedule::{Schedule, ScheduleError, ScheduleQuery, ScheduleSort},
    services::{NewService, Services},
    stage_events::{NewStageEvent, StageEvents},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionPut, Versions},
};
use tracersaurus_domain::{EventKind, Role, StageState, TenantName, parse_rfc3339, rfc3339};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgScheduleRepository, PgServiceRepository, PgStageEventRepository,
    PgTenantRepository, PgVersionRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const DATASET: &str = include_str!("../../../../tests/golden/v1/dataset.json");
const EXPECTED: &str = include_str!("../../../../tests/golden/v1/expected/schedule.json");

/// The time of the step being replayed.
struct StepClock(AtomicU64);

impl Clock for StepClock {
    fn now(&self) -> SystemTime {
        UNIX_EPOCH + Duration::from_micros(self.0.load(Ordering::SeqCst))
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, Box<dyn std::error::Error>> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("missing {key} in {value}").into())
}

#[tokio::test]
async fn the_schedule_matches_the_golden_answers() -> TestResult {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 8,
        connect_timeout: Duration::from_secs(2),
    })?;
    let dataset: Value = serde_json::from_str(DATASET)?;
    let expected: Value = serde_json::from_str(EXPECTED)?;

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
    let events = StageEvents::new(
        Arc::new(PgStageEventRepository::new(pool.clone())),
        clock.clone(),
        Arc::new(TracingAuditLog),
    );
    // ref -> ID, for projects, stages ("p.shop/prod"), services, service versions and events.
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
                            labels: body["labels"]
                                .as_array()
                                .map(|l| {
                                    l.iter()
                                        .filter_map(|v| v.as_str().map(str::to_owned))
                                        .collect()
                                })
                                .unwrap_or_default(),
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
                let tags: BTreeMap<String, String> = body["tags"]
                    .as_object()
                    .map(|t| {
                        t.iter()
                            .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                            .collect()
                    })
                    .unwrap_or_default();
                let service = services
                    .create(
                        who,
                        project,
                        NewService {
                            name: text(body, "name")?.to_owned(),
                            description: None,
                            purl: body["purl"].as_str().map(str::to_owned),
                            tags,
                            version_rule: None,
                        },
                    )
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                ids.insert(text(step, "ref")?.to_owned(), service.id);
            }
            "putServiceVersion" => {
                let service = ids.get(text(step, "service")?).ok_or("service ref")?;
                let tags: Option<BTreeMap<String, String>> = body["tags"].as_object().map(|t| {
                    t.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                        .collect()
                });
                let (version, _) = versions
                    .put(
                        who,
                        service,
                        text(step, "version")?,
                        None,
                        VersionPut {
                            release_notes: body["releaseNotes"].as_str().map(str::to_owned),
                            tags,
                        },
                    )
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                ids.insert(text(step, "ref")?.to_owned(), version.id);
            }
            "recordStageEvent" => {
                let version = ids
                    .get(text(step, "serviceVersion")?)
                    .ok_or("version ref")?;
                let stage = ids.get(text(body, "stage")?).ok_or("stage ref")?;
                let kind = EventKind::parse(text(body, "kind")?).ok_or("kind")?;
                let recorded = events
                    .record(
                        who,
                        version,
                        Some(text(step, "idempotencyKey")?),
                        NewStageEvent {
                            stage_id: stage.clone(),
                            kind,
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
            _ => {}
        }
    }

    // The schedule is asked on the dataset's "today", 2027-01-20.
    let today = parse_rfc3339("2027-01-20T12:00:00Z").ok_or("today")?;
    let schedule = Schedule::new(
        Arc::new(PgScheduleRepository::new(pool.clone())),
        Arc::new(FixedClock(today)),
    );
    let by_id: HashMap<&String, &String> = ids.iter().map(|(r, id)| (id, r)).collect();
    for case in expected["cases"].as_array().ok_or("cases")? {
        let id = text(case, "id")?;
        let who = callers.get(text(case, "as")?).ok_or("caller")?;
        let params = &case["params"];
        let mut query = ScheduleQuery::range(text(params, "from")?, text(params, "to")?);
        query.sort = ScheduleSort::Date;
        query.limit = 200;
        if let Some(state) = params["state"].as_str() {
            query.state = Some(match state {
                "planned" => StageState::Planned,
                "released" => StageState::Released,
                "skipped" => StageState::Skipped,
                _ => StageState::NotPlanned,
            });
        }
        if let Some(project) = params["project"].as_str() {
            query.project_id = Some(ids.get(project).ok_or("project ref")?.clone());
        }
        let result = schedule.get(who, query).await;
        if let Some(status) = case["expect"]["status"].as_u64() {
            assert_eq!(status, 422, "{id}: only 422 is expected");
            assert!(
                matches!(result, Err(ScheduleError::Invalid(_))),
                "{id}: {result:?}"
            );
            continue;
        }
        let page = result.map_err(|e| format!("{id}: {e:?}"))?;
        let want = case["expect"]["items"].as_array().ok_or("items")?;
        let got: Vec<(String, String)> = page
            .items
            .iter()
            .map(|i| {
                (
                    by_id
                        .get(&i.service_version_id)
                        .map_or("?", |r| r.as_str())
                        .to_owned(),
                    by_id
                        .get(&i.stage_id)
                        .map_or("?", |r| r.as_str())
                        .to_owned(),
                )
            })
            .collect();
        let wanted: Vec<(String, String)> = want
            .iter()
            .map(|w| {
                Ok((
                    text(w, "serviceVersion")?.to_owned(),
                    text(w, "stage")?.to_owned(),
                ))
            })
            .collect::<Result<_, Box<dyn std::error::Error>>>()?;
        assert_eq!(got, wanted, "{id}: entries and order");
        if text(case, "compare")?.contains("fields as listed") {
            for (item, w) in page.items.iter().zip(want) {
                let ctx = format!("{id}: {} / {}", item.version, item.stage_name);
                for (key, actual) in [
                    ("projectName", Some(item.project_name.clone())),
                    ("serviceName", Some(item.service_name.clone())),
                    ("version", Some(item.version.clone())),
                    ("stageName", Some(item.stage_name.clone())),
                    ("state", Some(item.state.as_str().to_owned())),
                    ("plannedDate", item.planned_date.clone()),
                    ("actualAt", item.actual_at.map(rfc3339)),
                ] {
                    // Listed fields are equal; an unlisted date field must be absent.
                    let listed = w[key].as_str();
                    if listed.is_some() || key == "plannedDate" || key == "actualAt" {
                        assert_eq!(listed.map(str::to_owned), actual, "{ctx}: {key}");
                    }
                }
                assert_eq!(
                    w["releaseOfRecord"].as_bool(),
                    Some(item.release_of_record),
                    "{ctx}"
                );
                assert_eq!(w["late"].as_bool(), Some(item.late), "{ctx}: late");
            }
        }
    }
    // The replay really wrote the dataset's 20 stage events (as the table owner, past row-level security).
    #[derive(diesel::QueryableByName)]
    struct Count {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        n: i64,
    }
    let mut owner = db.owner().await?;
    let count: Count = diesel::sql_query("SELECT count(*) AS n FROM stage_events")
        .get_result(&mut owner)
        .await?;
    assert_eq!(count.n, 20);
    db.drop().await?;
    Ok(())
}
