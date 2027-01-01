//! HTTP behavior of `listPackageDependents` with `asOf` (REQ-PKG-011): the
//! refusals, the echoed time and the cursor, against a canned traversal.

use std::{pin::Pin, sync::Arc, time::SystemTime};

use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use tracersaurus_api::{Authentication, Limits, Metrics, dependents_routes, router_observed, v1};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependents::{
        DependentError, DependentRepository, DependentRow, DependentSet, DependentTarget,
        Dependents, Published,
    },
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    stage_events::{StageEvents, StageStatusItem},
    stage_rules::Requirement,
    testing::InMemoryProjects,
};
use tracersaurus_domain::{Role, StageState, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fut<'a, T> = Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const PACKAGE: &str = "11111111-1111-4111-8111-111111111111";

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

/// Two dependents, both published to `prod` at any time; only `PACKAGE` exists.
struct Canned;

impl DependentRepository for Canned {
    fn find<'a>(
        &'a self,
        _: &'a TenantId,
        target: &'a DependentTarget,
        _: bool,
    ) -> Fut<'a, Result<Option<DependentSet>, DependentError>> {
        let known = *target == DependentTarget::Package(PACKAGE.to_owned());
        Box::pin(async move {
            Ok(known.then(|| DependentSet {
                rows: ["a", "b"]
                    .map(|id| DependentRow {
                        service_version_id: id.to_owned(),
                        service_id: id.to_owned(),
                        service_name: id.to_owned(),
                        project_id: "p".to_owned(),
                        project_name: "shop".to_owned(),
                        version: "1.0.0".to_owned(),
                        archived: false,
                        direct: true,
                        path: vec![],
                    })
                    .to_vec(),
                truncated: false,
            }))
        })
    }

    fn published_at<'a>(
        &'a self,
        _: &'a TenantId,
        versions: &'a [String],
        _: SystemTime,
    ) -> Fut<'a, Result<Published, DependentError>> {
        let stage = StageStatusItem {
            stage_id: "prod".to_owned(),
            stage_name: "prod".to_owned(),
            requirement: Requirement::Optional,
            state: StageState::Released,
            planned_date: None,
            actual_at: None,
            rolled_back_at: None,
        };
        Box::pin(async move {
            Ok(versions
                .iter()
                .map(|id| (id.clone(), (vec![stage.clone()], None)))
                .collect())
        })
    }
}

async fn get(path: &str) -> Result<(u16, Value), Box<dyn std::error::Error>> {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME)?,
        tenant: TenantName::new("acme")?,
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Viewer".to_owned(),
        role: Role::Viewer,
        api_key_id: None,
    };
    let events = Arc::new(StageEvents::new(
        Arc::new(InMemoryProjects::default()),
        Arc::new(FixedClock(SystemTime::UNIX_EPOCH)),
        Arc::new(Quiet),
    ));
    let app = router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1(
            Authentication::Dev(Box::new(context)),
            dependents_routes(Arc::new(Dependents::new(Arc::new(Canned), events))),
        ),
        Arc::new(Metrics::new()),
    );
    let response = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1{path}"))
                .body(Body::empty())?,
        )
        .await?;
    let status = response.status().as_u16();
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

#[tokio::test]
async fn a_past_list_repeats_the_time_and_its_cursor_belongs_to_it() -> TestResult {
    let base = format!("/packages/{PACKAGE}/dependents?stageId=prod&limit=1");
    let past = format!("{base}&asOf=2027-01-03T00:00:00Z");
    let (status, body) = get(&past).await?;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["asOf"], "2027-01-03T00:00:00Z");
    let cursor = body["nextCursor"]
        .as_str()
        .ok_or("no next page")?
        .to_owned();
    let (status, body) = get(&format!("{past}&cursor={cursor}")).await?;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["items"][0]["serviceVersion"]["serviceVersionId"], "b");
    // The cursor of one time is refused without it and with another.
    for other in [base.clone(), format!("{base}&asOf=2027-01-04T00:00:00Z")] {
        let (status, body) = get(&format!("{other}&cursor={cursor}")).await?;
        assert_eq!(status, 400, "{body}");
    }
    let (_, current) = get(&base).await?;
    assert!(current.get("asOf").is_none(), "{current}");
    Ok(())
}

#[tokio::test]
async fn refused_requests_for_a_past_date() -> TestResult {
    let package = format!("/packages/{PACKAGE}/dependents");
    for (path, expected) in [
        (format!("{package}?asOf=2027-01-03T00:00:00Z"), 422),
        (format!("{package}?stageId=prod&asOf=yesterday"), 400),
        (
            "/packages/22222222-2222-4222-8222-222222222222/dependents\
             ?stageId=prod&asOf=2027-01-03T00:00:00Z"
                .to_owned(),
            404,
        ),
        (
            format!("/service-versions/{PACKAGE}/dependents?asOf=2027-01-03T00:00:00Z"),
            400,
        ),
    ] {
        let (status, body) = get(&path).await?;
        assert_eq!(status, expected, "{path}: {body}");
    }
    Ok(())
}
