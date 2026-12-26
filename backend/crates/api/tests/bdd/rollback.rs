//! Steps of `rollback.feature`: releases taken back from a stage.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use axum::{body::Body, http::Request};
use cucumber::{given, then, when};
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_application::dependents::{
    DependentError, DependentRepository, DependentRow, DependentSet, DependentTarget,
};
use tracersaurus_domain::{TenantId, parse_rfc3339};

use super::{Scenario, set_role};

const SERVICE: &str = "orders";
const PROJECT: &str = "shop";
const PROD: &str = "prod";

/// Which versions contain which package. The traversal itself is tested with
/// the database; here only the stage filter matters.
#[derive(Default)]
pub struct Contents(Mutex<HashMap<String, Vec<DependentRow>>>);

impl DependentRepository for Contents {
    fn find<'a>(
        &'a self,
        _: &'a TenantId,
        target: &'a DependentTarget,
        _: bool,
    ) -> std::pin::Pin<
        Box<dyn Future<Output = Result<Option<DependentSet>, DependentError>> + Send + 'a>,
    > {
        Box::pin(async move {
            let (DependentTarget::Package(id) | DependentTarget::ServiceVersion(id)) = target;
            let rows = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            Ok(rows.get(id).map(|rows| DependentSet {
                rows: rows.clone(),
                truncated: false,
            }))
        })
    }
}

/// The ID that stands for the only package of a scenario.
const PACKAGE: &str = "11111111-1111-4111-8111-111111111111";

impl Scenario {
    fn id_of(&self, version: &str) -> String {
        self.version_ids[&format!("{SERVICE} {version}")].clone()
    }

    fn prod(&self) -> String {
        self.stage_ids[&(PROJECT.to_owned(), PROD.to_owned())].clone()
    }

    fn event(&self, kind: &str, at: Option<&str>, reason: Option<&str>) -> Value {
        let mut event = json!({ "stageId": self.prod(), "kind": kind });
        if let Some(at) = at {
            event["actualAt"] = json!(at);
        }
        if let Some(reason) = reason {
            event["reason"] = json!(reason);
        }
        event
    }

    async fn post(&mut self, version: &str, event: Value) {
        let path = format!("/service-versions/{}/stage-events", self.id_of(version));
        self.call("POST", &path, None, Some(event)).await;
    }

    async fn recorded(&mut self, version: &str, kind: &str, at: Option<&str>) {
        let reason = (kind == "rolledBack").then_some("Checkout errors");
        let event = self.event(kind, at, reason);
        self.post(version, event).await;
        assert_eq!(self.status, 201, "{:?}", self.body);
    }

    /// The history of the version; leaves the answer of the last step alone.
    async fn history(&mut self, version: &str) -> Vec<Value> {
        let kept = (self.status, self.body.clone());
        let path = format!("/service-versions/{}/stage-events", self.id_of(version));
        self.call("GET", &path, None, None).await;
        let found = self.body["items"].as_array().cloned().unwrap_or_default();
        (self.status, self.body) = kept;
        found
    }

    async fn remember(&mut self, version: &str) {
        self.history_before = self.history(version).await;
    }

    async fn prod_status(&mut self, version: &str) -> (Value, Value) {
        let path = format!("/service-versions/{}", self.id_of(version));
        self.call("GET", &path, None, None).await;
        assert_eq!(self.status, 200, "{:?}", self.body);
        let stage = self.body["stages"]
            .as_array()
            .and_then(|all| all.iter().find(|s| s["stageName"] == PROD))
            .cloned()
            .unwrap_or_default();
        (stage, self.body["releasedAt"].clone())
    }

    async fn register_at_prod(&mut self, version: &str, date: Option<&str>) {
        self.remember(version).await;
        let mut body = json!({
            "project": PROJECT, "service": SERVICE, "version": version, "stage": PROD,
        });
        if let Some(date) = date {
            body["date"] = json!(date);
        }
        self.call("POST", "/releases", None, Some(body)).await;
    }

    fn today(&self) -> String {
        tracersaurus_domain::utc_date(tracersaurus_application::ports::Clock::now(&*self.clock))
    }

    fn pointers(&self) -> Vec<&str> {
        self.body["errors"]
            .as_array()
            .map(|all| all.iter().filter_map(|e| e["pointer"].as_str()).collect())
            .unwrap_or_default()
    }
}

#[given(regex = r#"^"orders ([^"]+)" was released to "prod" at "([^"]+)" and rolled back$"#)]
async fn released_and_rolled_back_at(world: &mut Scenario, version: String, at: String) {
    world.recorded(&version, "released", Some(&at)).await;
    world.recorded(&version, "rolledBack", None).await;
}

#[given(regex = r#"^"orders ([^"]+)" was released to "prod" and then rolled back$"#)]
#[given(regex = r#"^"orders ([^"]+)" was released to "prod" today and then rolled back$"#)]
async fn released_and_rolled_back(world: &mut Scenario, version: String) {
    world.recorded(&version, "released", None).await;
    world.recorded(&version, "rolledBack", None).await;
}

#[given(
    regex = r#"^"orders ([^"]+)" was released to "prod" on "([^"]+)", rolled back on "([^"]+)" and released on "([^"]+)"$"#
)]
async fn released_twice(
    world: &mut Scenario,
    version: String,
    first: String,
    back: String,
    second: String,
) {
    for (kind, date) in [
        ("released", first),
        ("rolledBack", back),
        ("released", second),
    ] {
        let at = format!("{date}T08:00:00Z");
        world.recorded(&version, kind, Some(&at)).await;
    }
}

#[given(regex = r#"^"orders ([^"]+)" was rolled back from "prod" at "([^"]+)"$"#)]
async fn rolled_back_from(world: &mut Scenario, version: String, at: String) {
    world.recorded(&version, "rolledBack", Some(&at)).await;
}

#[given(regex = r#"^it was rolled back at "([^"]+)"$"#)]
async fn it_was_rolled_back(world: &mut Scenario, at: String) {
    world.recorded("2.5.0", "rolledBack", Some(&at)).await;
}

#[given(regex = r"^nothing else happened$")]
fn nothing_else(_world: &mut Scenario) {}

#[given(regex = r#"^it is "([^"]+)" and "orders ([^"]+)" is published to "prod"$"#)]
async fn published_at_a_time(world: &mut Scenario, now: String, version: String) {
    let now = parse_rfc3339(&now).unwrap_or_else(|| unreachable!("not a time: {now}"));
    world.clock.set(now);
    world.recorded(&version, "released", None).await;
}

#[given(regex = r#"^"orders ([^"]+)" contains the package "([^"]+)"$"#)]
fn contains_package(world: &mut Scenario, version: String, _package: String) {
    let row = DependentRow {
        service_version_id: world.id_of(&version),
        service_id: world.service(SERVICE),
        service_name: SERVICE.to_owned(),
        project_id: world.project(PROJECT),
        project_name: PROJECT.to_owned(),
        version,
        archived: false,
        direct: true,
        path: vec![],
    };
    let mut rows = world
        .contents
        .0
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    rows.entry(PACKAGE.to_owned()).or_default().push(row);
}

#[when(
    regex = r#"^I record a "(released|rolledBack)" event for "orders ([^"]+)" at "prod"(?: at "([^"]+)")?(?: with reason "([^"]+)")?(?: without a reason)?$"#
)]
async fn record_an_event(
    world: &mut Scenario,
    kind: String,
    version: String,
    at: String,
    reason: String,
) {
    let at = (!at.is_empty()).then_some(at);
    let reason = (!reason.is_empty()).then_some(reason);
    let event = world.event(&kind, at.as_deref(), reason.as_deref());
    world.post(&version, event).await;
}

#[when(
    regex = r#"^I record a "rolledBack" event for "orders ([^"]+)" of tenant "acme" with reason "([^"]+)"$"#
)]
async fn record_for_another_tenant(world: &mut Scenario, version: String, reason: String) {
    let event = world.event("rolledBack", None, Some(&reason));
    world.post(&version, event).await;
    // Nothing changed for the owner.
    let (status, body) = (world.status, world.body.clone());
    set_role(world, "user".to_owned(), "acme".to_owned());
    assert!(world.history(&version).await.is_empty());
    (world.status, world.body) = (status, body);
}

#[when(regex = r#"^I roll it back at "([^"]+)"$"#)]
async fn roll_it_back(world: &mut Scenario, at: String) {
    world.remember("2.5.0").await;
    let event = world.event("rolledBack", Some(&at), Some("Checkout errors"));
    world.post("2.5.0", event).await;
}

#[when(regex = r#"^I correct the release time to "([^"]+)"$"#)]
async fn correct_release_time(world: &mut Scenario, at: String) {
    world.remember("2.5.0").await;
    let release = world
        .history_before
        .iter()
        .find(|e| e["kind"] == "released")
        .map(|e| e["id"].clone())
        .unwrap_or_default();
    let mut event = world.event("released", Some(&at), Some("wrong time"));
    event["supersedes"] = release;
    world.post("2.5.0", event).await;
}

#[when(regex = r#"^I release it again at "([^"]+)"$"#)]
async fn release_it_again(world: &mut Scenario, at: String) {
    world.remember("2.5.0").await;
    let event = world.event("released", Some(&at), None);
    world.post("2.5.0", event).await;
}

#[when(regex = r#"^two "rolledBack" events are sent at the same time$"#)]
async fn two_at_once(world: &mut Scenario) {
    let path = format!(
        "/api/v1/service-versions/{}/stage-events",
        world.id_of("2.5.0")
    );
    let event = world.event("rolledBack", None, Some("Checkout errors"));
    let send = |key: &str| {
        let request = Request::builder()
            .method("POST")
            .uri(path.as_str())
            .header("content-type", "application/json")
            .header("idempotency-key", key)
            .body(Body::from(event.to_string()))
            .unwrap_or_else(|e| unreachable!("{e}"));
        world.app().oneshot(request)
    };
    let (first, second) = tokio::join!(send("rollback-first"), send("rollback-second"));
    world.statuses = [first, second]
        .into_iter()
        .map(|r| r.unwrap_or_else(|e| unreachable!("{e}")).status().as_u16())
        .collect();
}

#[when(
    regex = r#"^I supersede the rollback by a "released" event at "([^"]+)" with reason "([^"]+)"$"#
)]
async fn supersede_the_rollback(world: &mut Scenario, at: String, reason: String) {
    let rollback = world
        .history("2.5.0")
        .await
        .into_iter()
        .find(|e| e["kind"] == "rolledBack")
        .map(|e| e["id"].clone())
        .unwrap_or_default();
    let mut event = world.event("released", Some(&at), Some(&reason));
    event["supersedes"] = rollback;
    world.post("2.5.0", event).await;
}

#[when(regex = r#"^I get the staging board of "shop"$"#)]
async fn get_board(world: &mut Scenario) {
    let path = format!("/projects/{}/staging", world.project(PROJECT));
    world.call("GET", &path, None, None).await;
}

#[when(regex = r#"^I list the dependents of "([^"]+)" for the stage "prod"$"#)]
async fn dependents_at_prod(world: &mut Scenario, _package: String) {
    let path = format!("/packages/{PACKAGE}/dependents");
    // Without the filter the version is there.
    world.call("GET", &path, None, None).await;
    assert_eq!(world.body["items"].as_array().map(Vec::len), Some(1));
    let path = format!("{path}?stageId={}", world.prod());
    world.call("GET", &path, None, None).await;
}

#[when(regex = r#"^a pipeline registers "orders ([^"]+)" for "prod" without a date$"#)]
async fn pipeline_without_date(world: &mut Scenario, version: String) {
    world.register_at_prod(&version, None).await;
}

#[when(regex = r#"^a pipeline registers "orders ([^"]+)" for "prod" with the date "([^"]+)"$"#)]
async fn pipeline_with_date(world: &mut Scenario, version: String, date: String) {
    world.register_at_prod(&version, Some(&date)).await;
}

#[when(regex = r#"^a pipeline registers "orders ([^"]+)" for "prod" with today's date$"#)]
async fn pipeline_with_today(world: &mut Scenario, version: String) {
    let today = world.today();
    world.register_at_prod(&version, Some(&today)).await;
}

#[when(regex = r#"^I get the schedule from "([^"]+)" to "([^"]+)"$"#)]
async fn get_schedule(world: &mut Scenario, from: String, to: String) {
    let path = format!("/schedule?from={from}&to={to}");
    world.call("GET", &path, None, None).await;
}

#[then(
    regex = r#"^the stage "prod" of "orders ([^"]+)" is "released" with rolledBackAt "([^"]+)"$"#
)]
async fn rolled_back_stage(world: &mut Scenario, version: String, at: String) {
    let (stage, _) = world.prod_status(&version).await;
    assert_eq!(stage["state"], "released");
    assert_eq!(stage["rolledBackAt"], at.as_str());
}

#[then(regex = r#"^releasedAt of "orders ([^"]+)" is "([^"]+)"$"#)]
async fn released_at_of(world: &mut Scenario, version: String, at: String) {
    let (_, released_at) = world.prod_status(&version).await;
    assert_eq!(released_at, at.as_str());
}

#[then(regex = r#"^the response status is (\d+) and names "([^"]+)"$"#)]
fn status_and_field(world: &mut Scenario, status: u16, pointer: String) {
    assert_eq!(world.status, status, "{:?}", world.body);
    assert_eq!(world.pointers(), [pointer]);
}

#[then(regex = r"^the response status is (\d+) and the history is unchanged$")]
async fn status_and_history(world: &mut Scenario, status: u16) {
    assert_eq!(world.status, status, "{:?}", world.body);
    assert_eq!(world.history("2.5.0").await, world.history_before);
}

#[then(regex = r"^one gets (\d+) and the other gets (\d+)$")]
fn one_and_other(world: &mut Scenario, one: u16, other: u16) {
    let mut found = world.statuses.clone();
    found.sort_unstable();
    assert_eq!(found, [one, other]);
}

#[then(regex = r#"^"orders ([^"]+)" has no rolledBackAt at "prod" and releasedAt is "([^"]+)"$"#)]
async fn published_since(world: &mut Scenario, version: String, at: String) {
    let (stage, released_at) = world.prod_status(&version).await;
    assert!(stage.get("rolledBackAt").is_none(), "{stage}");
    assert_eq!(released_at, at.as_str());
}

#[then(regex = r#"^the stage "prod" of "orders ([^"]+)" has no rolledBackAt$"#)]
async fn published(world: &mut Scenario, version: String) {
    let (stage, _) = world.prod_status(&version).await;
    assert_eq!(stage["state"], "released");
    assert!(stage.get("rolledBackAt").is_none(), "{stage}");
}

#[then(regex = r#"^the cell "orders" / "prod" has latestReleased "([^"]+)"$"#)]
fn latest_released(world: &mut Scenario, version: String) {
    assert_eq!(world.status, 200, "{:?}", world.body);
    let prod = world.prod();
    let cell = world.body["rows"]
        .as_array()
        .and_then(|rows| rows.iter().find(|r| r["serviceName"] == SERVICE))
        .and_then(|row| row["cells"].as_array())
        .and_then(|cells| cells.iter().find(|c| c["stageId"] == prod.as_str()))
        .cloned()
        .unwrap_or_default();
    assert_eq!(cell["latestReleased"]["version"], version.as_str());
}

#[then(regex = r#"^"orders ([^"]+)" is not listed$"#)]
fn not_listed(world: &mut Scenario, _version: String) {
    assert_eq!(world.status, 200, "{:?}", world.body);
    assert_eq!(world.body["items"], json!([]));
}

#[then(regex = r"^the response status is (\d+) and no event is recorded$")]
async fn nothing_recorded(world: &mut Scenario, status: u16) {
    assert_eq!(world.status, status, "{:?}", world.body);
    assert_eq!(world.history("2.5.0").await, world.history_before);
}

#[then(regex = r"^the response status is (\d+) and the version stays rolled back$")]
async fn stays_rolled_back(world: &mut Scenario, status: u16) {
    nothing_recorded(world, status).await;
    let (stage, _) = world.prod_status("2.5.0").await;
    assert!(stage["rolledBackAt"].is_string(), "{stage}");
}

#[then(
    regex = r#"^the entry "orders ([^"]+)" / "prod" has actualAt "([^"]+)" and rolledBackAt "([^"]+)"$"#
)]
fn schedule_entry(world: &mut Scenario, version: String, at: String, back: String) {
    assert_eq!(world.status, 200, "{:?}", world.body);
    let entry = world.body["items"]
        .as_array()
        .and_then(|all| {
            all.iter()
                .find(|e| e["version"] == version.as_str() && e["stageName"] == PROD)
        })
        .cloned()
        .unwrap_or_default();
    assert_eq!(entry["actualAt"], at.as_str());
    assert_eq!(entry["rolledBackAt"], back.as_str());
}
