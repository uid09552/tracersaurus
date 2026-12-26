//! Steps of `as-of-board.feature`: the staging board on a past date.

use cucumber::{given, then, when};
use serde_json::{Value, json};
use tracersaurus_domain::parse_rfc3339;

use super::Scenario;

const PROJECT: &str = "shop";

impl Scenario {
    async fn board(&mut self, query: &str) {
        let path = format!("/projects/{}/staging{query}", self.project(PROJECT));
        self.call("GET", &path, None, None).await;
    }

    /// The `latestReleased` of a cell of the board just read, `null` without one.
    fn latest_of(&self, service: &str, stage: &str) -> Value {
        assert_eq!(self.status, 200, "{:?}", self.body);
        let stage = &self.stage_ids[&(PROJECT.to_owned(), stage.to_owned())];
        self.body["rows"]
            .as_array()
            .and_then(|rows| rows.iter().find(|r| r["serviceName"] == service))
            .and_then(|row| row["cells"].as_array())
            .and_then(|cells| cells.iter().find(|c| c["stageId"] == stage.as_str()))
            .unwrap_or_else(|| unreachable!("no cell {service}: {}", self.body))["latestReleased"]
            .clone()
    }
}

#[given(regex = r#"^the project "shop" has services "orders" and "cart"$"#)]
async fn has_two_services(world: &mut Scenario) {
    for service in ["orders", "cart"] {
        world.register(PROJECT, service, json!({})).await;
        assert_eq!(world.status, 201, "{:?}", world.body);
    }
}

#[given(regex = r#"^that release was corrected on "([^"]+)" to "([^"]+)"$"#)]
async fn corrected_later(world: &mut Scenario, on: String, to: String) {
    let on = parse_rfc3339(&format!("{on}T00:00:00Z"))
        .unwrap_or_else(|| unreachable!("not a date: {on}"));
    world.clock.set(on);
    let version = world.version_ids["orders 2.4.0"].clone();
    let path = format!("/service-versions/{version}/stage-events");
    world.call("GET", &path, None, None).await;
    let release = world.body["items"][0]["id"].clone();
    let event = json!({
        "stageId": world.body["items"][0]["stageId"], "kind": "released",
        "actualAt": to, "supersedes": release, "reason": "wrong time",
    });
    world.call("POST", &path, None, Some(event)).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
}

#[given(
    regex = r#"^"orders ([^"]+)" and "orders ([^"]+)" were both released to "([^"]+)" at "([^"]+)"$"#
)]
async fn both_released(
    world: &mut Scenario,
    first: String,
    second: String,
    stage: String,
    at: String,
) {
    for version in [first, second] {
        let event = json!({ "kind": "released", "actualAt": at });
        world.record_event("orders", &version, &stage, event).await;
        assert_eq!(world.status, 201, "{:?}", world.body);
    }
}

#[given(regex = r#"^the stage "([^"]+)" is archived today$"#)]
async fn stage_archived(world: &mut Scenario, stage: String) {
    let id = &world.stage_ids[&(PROJECT.to_owned(), stage)];
    let path = format!("/projects/{}/stages/{id}", world.project(PROJECT));
    let change = json!({ "archived": true });
    world.call("PATCH", &path, None, Some(change)).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[given(regex = r#"^the service "([^"]+)" is archived today$"#)]
async fn service_archived(world: &mut Scenario, service: String) {
    let path = format!("/services/{}", world.service(&service));
    let tag = world.call("GET", &path, None, None).await;
    let change = json!({ "archived": true });
    world
        .call("PATCH", &path, tag.as_deref(), Some(change))
        .await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[when(regex = r#"^I get the staging board of "shop" as of "([^"]+)"$"#)]
async fn board_as_of(world: &mut Scenario, time: String) {
    world.board(&format!("?asOf={time}")).await;
}

#[when(regex = r#"^I get the staging board of "shop" of tenant "acme" as of "([^"]+)"$"#)]
async fn board_of_another_tenant(world: &mut Scenario, time: String) {
    world.board(&format!("?asOf={time}")).await;
}

#[when(regex = r#"^I get the staging board of "shop" with asOf "([^"]+)"$"#)]
async fn board_with_as_of(world: &mut Scenario, time: String) {
    world.board(&format!("?asOf={time}")).await;
}

#[when(
    regex = r#"^I get the staging board of "shop" with a cursor of the current board and an asOf$"#
)]
async fn board_with_a_foreign_cursor(world: &mut Scenario) {
    world.board("?limit=1").await;
    let cursor = world.body["nextCursor"]
        .as_str()
        .unwrap_or_else(|| unreachable!("one page only: {}", world.body))
        .to_owned();
    world
        .board(&format!(
            "?limit=1&asOf=2027-01-03T00:00:00Z&cursor={cursor}"
        ))
        .await;
}

#[then(regex = r#"^the cell "([^"]+)" / "([^"]+)" has latestReleased "([^"]+)"$"#)]
fn latest_released(world: &mut Scenario, service: String, stage: String, version: String) {
    let found = world.latest_of(&service, &stage);
    if version == "nothing" {
        assert!(found.is_null(), "{found}");
    } else {
        assert_eq!(found["version"], version.as_str(), "{}", world.body);
    }
}

#[then(regex = r#"^the cell "([^"]+)" / "([^"]+)" has no latestReleased$"#)]
fn no_latest_released(world: &mut Scenario, service: String, stage: String) {
    let found = world.latest_of(&service, &stage);
    assert!(found.is_null(), "{found}");
}
