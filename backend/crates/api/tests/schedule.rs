//! HTTP behavior of `getSchedule` (REQ-SCH-001 to 004): the shape of an entry,
//! parameter validation (400), range rules (422) and paging.

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, SystemTime},
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use tracersaurus_api::{Authentication, Limits, Metrics, router_observed, schedule_routes, v1};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::{NewProject, Projects},
    schedule::Schedule,
    services::{NewService, Services},
    stage_events::{NewStageEvent, StageEvents},
    testing::InMemoryProjects,
    versions::{VersionPut, Versions},
};
use tracersaurus_domain::{EventKind, Role, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
/// 2027-01-20T10:00:00Z.
const TODAY: u64 = 1_800_439_200;

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

fn context(role: Role) -> AuthContext {
    AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role,
        api_key_id: None,
    }
}

struct World {
    app: Router,
}

/// Three entries: orders 3.4.0 released at prod on 16 January (planned the 14th),
/// cart 2.0.0 planned at dev for the 5th, and cart 2.0.0 planned at prod for the 25th.
async fn world(role: Role) -> Result<World, Box<dyn std::error::Error>> {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000),
    ));
    let who = context(Role::User);
    let created = Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))
        .create(
            &who,
            NewProject {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: None,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let stages: Vec<String> = store
        .stages_of(&created.project.id)
        .into_iter()
        .map(|s| s.id)
        .collect();
    let services = Services::new(store.clone(), clock.clone(), Arc::new(Quiet));
    let versions = Versions::new(store.clone(), clock.clone(), Arc::new(Quiet));
    let events = StageEvents::new(store.clone(), clock, Arc::new(Quiet));
    let mut ids = Vec::new();
    for (name, version) in [("orders", "3.4.0"), ("cart", "2.0.0")] {
        let service = services
            .create(
                &who,
                &created.project.id,
                NewService {
                    name: name.to_owned(),
                    description: None,
                    purl: None,
                    tags: BTreeMap::new(),
                    version_rule: None,
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        let v = versions
            .put(&who, &service.id, version, None, VersionPut::default())
            .await
            .map_err(|e| format!("{e:?}"))?;
        ids.push(v.0.id);
    }
    let event = |stage: &str, kind, date: Option<&str>, at: Option<&str>| NewStageEvent {
        stage_id: stage.to_owned(),
        kind,
        planned_date: date.map(str::to_owned),
        actual_at: at.map(str::to_owned),
        reason: None,
        supersedes: None,
    };
    let plans = [
        (0, 2, EventKind::Planned, Some("2027-01-14"), None),
        (
            0,
            2,
            EventKind::Released,
            None,
            Some("2027-01-16T09:30:00Z"),
        ),
        (1, 0, EventKind::Planned, Some("2027-01-05"), None),
        (1, 2, EventKind::Planned, Some("2027-01-25"), None),
    ];
    for (n, (version, stage, kind, date, at)) in plans.into_iter().enumerate() {
        events
            .record(
                &who,
                &ids[version],
                Some(&format!("api-schedule-key-{n}")),
                event(&stages[stage], kind, date, at),
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    let schedule = Arc::new(Schedule::new(
        store,
        Arc::new(FixedClock(
            SystemTime::UNIX_EPOCH + Duration::from_secs(TODAY),
        )),
    ));
    Ok(World {
        app: router_observed(
            Limits::default(),
            Arc::new(Ready),
            v1(
                Authentication::Dev(Box::new(context(role))),
                schedule_routes(schedule),
            ),
            Arc::new(Metrics::new()),
        ),
    })
}

async fn get(w: &World, query: &str) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let request = Request::builder()
        .uri(format!("/api/v1/schedule{query}"))
        .body(Body::empty())?;
    let response = w.app.clone().oneshot(request).await?;
    let status = response.status();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

const JANUARY: &str = "?from=2027-01-01&to=2027-01-31";

fn names(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|i| {
                    format!(
                        "{} {}/{}",
                        i["serviceName"].as_str().unwrap_or("?"),
                        i["version"].as_str().unwrap_or("?"),
                        i["stageName"].as_str().unwrap_or("?")
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

#[tokio::test]
async fn a_viewer_reads_entries_with_the_contract_fields() -> TestResult {
    let w = world(Role::Viewer).await?;
    let (status, body) = get(&w, JANUARY).await?;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        names(&body),
        ["cart 2.0.0/dev", "orders 3.4.0/prod", "cart 2.0.0/prod"]
    );
    let released = &body["items"][1];
    assert_eq!(released["state"], "released");
    assert_eq!(released["plannedDate"], "2027-01-14");
    assert_eq!(released["actualAt"], "2027-01-16T09:30:00Z");
    assert_eq!(released["releaseOfRecord"], true);
    assert_eq!(released["projectName"], "shop");
    assert_eq!(released["late"], true);
    assert!(released.get("archived").is_none(), "{released}");
    assert!(body["items"][0]["actualAt"].is_null() && body["items"][0].get("actualAt").is_none());
    assert_eq!(body["items"][0]["late"], true);
    assert_eq!(body["items"][2]["late"], false);
    Ok(())
}

#[tokio::test]
async fn filters_sort_and_paging_work_over_http() -> TestResult {
    let w = world(Role::User).await?;
    let (_, body) = get(&w, &format!("{JANUARY}&state=planned&late=true")).await?;
    assert_eq!(names(&body), ["cart 2.0.0/dev"]);
    let (_, body) = get(&w, &format!("{JANUARY}&q=ORDERS")).await?;
    assert_eq!(names(&body), ["orders 3.4.0/prod"]);
    let (_, body) = get(&w, &format!("{JANUARY}&sort=-date")).await?;
    assert_eq!(names(&body)[0], "cart 2.0.0/prod");
    let (_, body) = get(&w, &format!("{JANUARY}&includeArchived=true")).await?;
    assert_eq!(body["items"][0]["archived"], false);

    let (_, first) = get(&w, &format!("{JANUARY}&limit=2")).await?;
    assert_eq!(first["items"].as_array().map(Vec::len), Some(2));
    let cursor = first["nextCursor"].as_str().ok_or("no cursor")?;
    let (_, second) = get(&w, &format!("{JANUARY}&limit=2&cursor={cursor}")).await?;
    assert_eq!(names(&second), ["cart 2.0.0/prod"]);
    assert!(second.get("nextCursor").is_none());
    Ok(())
}

#[tokio::test]
async fn malformed_parameters_are_a_400_that_names_them() -> TestResult {
    let w = world(Role::User).await?;
    for (query, pointer) in [
        ("", "from"),
        ("?from=2027-01-01", "to"),
        ("?from=yesterday&to=2027-01-31", "from"),
        ("?from=2027-02-30&to=2027-03-01", "from"),
        ("?from=2027-01-01&to=2027-01-31&state=done", "state"),
        ("?from=2027-01-01&to=2027-01-31&late=maybe", "late"),
        ("?from=2027-01-01&to=2027-01-31&q=a", "q"),
        ("?from=2027-01-01&to=2027-01-31&serviceId=nope", "serviceId"),
        ("?from=2027-01-01&to=2027-01-31&colour=red", "colour"),
        ("?from=2027-01-01&to=2027-01-31&sort=size", "sort"),
        ("?from=2027-01-01&to=2027-01-31&cursor=!!", "cursor"),
    ] {
        let (status, body) = get(&w, query).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        assert!(body.to_string().contains(pointer), "{query}: {body}");
    }
    Ok(())
}

#[tokio::test]
async fn a_reversed_or_too_long_range_is_a_422() -> TestResult {
    let w = world(Role::User).await?;
    for query in [
        "?from=2027-01-31&to=2027-01-01",
        "?from=2027-01-01&to=2028-02-05",
    ] {
        let (status, body) = get(&w, query).await?;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{query}: {body}");
    }
    let (status, _) = get(&w, "?from=2027-01-01&to=2028-02-04").await?;
    assert_eq!(status, StatusCode::OK, "400 days is the longest range");
    Ok(())
}
