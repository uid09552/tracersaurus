//! Steps of `stages.feature` and `versions.feature`: stages, service versions and releases.

use cucumber::{given, then, when};
use serde_json::{Value, json};

use super::{Scenario, quoted};

/// The only service of these two features.
const SERVICE: &str = "orders";
const PROJECT: &str = "shop";

impl Scenario {
    /// The ID of "service version", creating the version on first use.
    async fn version(&mut self, service: &str, version: &str) -> String {
        let key = format!("{service} {version}");
        if let Some(id) = self.version_ids.get(&key) {
            return id.clone();
        }
        self.put_version(service, version, json!({})).await;
        assert_eq!(self.status, 201, "{:?}", self.body);
        self.version_ids[&key].clone()
    }

    async fn put_version(&mut self, service: &str, version: &str, body: Value) {
        let segment = version.replace(' ', "%20").replace('/', "%2F");
        let path = format!("/services/{}/versions/{segment}", self.service(service));
        self.call("PUT", &path, None, Some(body)).await;
        if self.status < 300 {
            let id = self.body["id"].as_str().unwrap_or_default().to_owned();
            self.version_ids.insert(format!("{service} {version}"), id);
        }
    }

    fn stage(&self, name: &str) -> String {
        self.stage_ids[&(PROJECT.to_owned(), name.to_owned())].clone()
    }

    async fn record_event(&mut self, service: &str, version: &str, stage: &str, mut event: Value) {
        let id = self.version(service, version).await;
        event["stageId"] = json!(self.stage(stage));
        let path = format!("/service-versions/{id}/stage-events");
        self.call("POST", &path, None, Some(event)).await;
    }

    async fn read_version(&mut self, service: &str, version: &str) {
        let id = self.version(service, version).await;
        self.call("GET", &format!("/service-versions/{id}"), None, None)
            .await;
        assert_eq!(self.status, 200, "{:?}", self.body);
    }

    async fn list_versions(&mut self, service: &str, query: &str) -> Vec<Value> {
        let path = format!("/services/{}/versions{query}", self.service(service));
        self.call("GET", &path, None, None).await;
        assert_eq!(self.status, 200, "{:?}", self.body);
        self.body["items"].as_array().cloned().unwrap_or_default()
    }

    async fn stage_names(&mut self) -> Vec<String> {
        self.stages_of(PROJECT)
            .await
            .iter()
            .map(|s| s["name"].as_str().unwrap_or_default().to_owned())
            .collect()
    }

    async fn change_stage(&mut self, stage: &str, change: Value) {
        let path = format!(
            "/projects/{}/stages/{}",
            self.project(PROJECT),
            self.stage(stage)
        );
        self.call("PATCH", &path, None, Some(change)).await;
    }

    fn stage_status(&self, stage: &str) -> Value {
        self.body["stages"]
            .as_array()
            .and_then(|all| all.iter().find(|s| s["stageName"] == stage))
            .cloned()
            .unwrap_or_else(|| unreachable!("no stage {stage} in {:?}", self.body))
    }
}

#[given(regex = r#"^the project "shop" has service "orders"$"#)]
async fn has_service(world: &mut Scenario) {
    world.register(PROJECT, SERVICE, json!({})).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
}

#[given(regex = r#"^the project "shop" has service "orders" with the rule "([^"]+)" mandatory$"#)]
async fn has_service_with_rule(world: &mut Scenario, stage: String) {
    has_service(world).await;
    let id = world.stage(&stage);
    world.set_rules(SERVICE, &[(id, "mandatory")]).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

// ---- versions.feature ----

#[when(regex = r#"^I put the versions (.+) of "orders"$"#)]
async fn put_versions(world: &mut Scenario, list: String) {
    world.statuses.clear();
    for version in quoted(&list) {
        world.put_version(SERVICE, &version, json!({})).await;
        world.statuses.push(world.status);
    }
}

#[then(regex = r"^each response status is (\d+)$")]
fn each_status(world: &mut Scenario, status: u16) {
    assert!(!world.statuses.is_empty());
    assert!(
        world.statuses.iter().all(|s| *s == status),
        "{:?}",
        world.statuses
    );
}

#[then(regex = r#"^"orders" has (\d+) versions$"#)]
async fn has_versions(world: &mut Scenario, count: usize) {
    assert_eq!(world.list_versions(SERVICE, "").await.len(), count);
}

#[then(regex = r#"^"orders" has no versions$"#)]
async fn has_no_versions(world: &mut Scenario) {
    let refused = world.status;
    assert!(world.list_versions(SERVICE, "").await.is_empty());
    world.status = refused;
}

#[given(regex = r#"^"orders" has versions (.+)$"#)]
async fn existing_versions(world: &mut Scenario, list: String) {
    for version in quoted(&list) {
        world.version(SERVICE, &version).await;
    }
}

#[when(regex = r#"^I list the versions of "orders" sorted by "([^"]+)"$"#)]
async fn sorted_versions(world: &mut Scenario, sort: String) {
    world.list_versions(SERVICE, &format!("?sort={sort}")).await;
}

#[then(regex = r#"^I see (".+) in that order$"#)]
fn versions_in_order(world: &mut Scenario, list: String) {
    let found: Vec<String> = world.body["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|v| v["version"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(found, quoted(&list));
}

#[when(regex = r#"^I get the service "orders"$"#)]
async fn get_service(world: &mut Scenario) {
    let path = format!("/services/{}", world.service(SERVICE));
    world.call("GET", &path, None, None).await;
}

#[then(regex = r#"^its latestVersion is "([^"]+)"$"#)]
fn latest_version(world: &mut Scenario, version: String) {
    assert_eq!(world.body["latestVersion"], version.as_str());
}

#[when(regex = r#"^I put version "([^"]*)" of "orders" with release notes "([^"]+)"$"#)]
async fn put_with_notes(world: &mut Scenario, version: String, notes: String) {
    world
        .put_version(SERVICE, &version, json!({ "releaseNotes": notes }))
        .await;
}

#[when(
    regex = r#"^I put version "([^"]+)" of "orders" with release notes "([^"]+)" and tag "([^"=]+)=([^"]+)"$"#
)]
async fn put_with_notes_and_tag(
    world: &mut Scenario,
    version: String,
    notes: String,
    key: String,
    value: String,
) {
    let body = json!({ "releaseNotes": notes, "tags": { key: value } });
    world.put_version(SERVICE, &version, body).await;
}

#[then(
    regex = r#"^"orders" has exactly one version "([^"]+)" with release notes "([^"]+)" and tag "([^"]+)" "([^"]+)"$"#
)]
async fn exactly_one_version(
    world: &mut Scenario,
    version: String,
    notes: String,
    key: String,
    value: String,
) {
    assert_eq!(world.list_versions(SERVICE, "").await.len(), 1);
    world.read_version(SERVICE, &version).await;
    assert_eq!(world.body["version"], version.as_str());
    assert_eq!(world.body["releaseNotes"], notes.as_str());
    assert_eq!(world.body["tags"][key.as_str()], value.as_str());
}

#[when(regex = r#"^I put version "([^"]+)" of "orders"$"#)]
async fn put_plain(world: &mut Scenario, version: String) {
    let version = if version == "a 129-character string" {
        "a".repeat(129)
    } else {
        version
    };
    world.put_version(SERVICE, &version, json!({})).await;
}

#[given(regex = r#"^"orders ([^"]+)" was released to "([^"]+)" at "([^"]+)"$"#)]
async fn released_at(world: &mut Scenario, version: String, stage: String, at: String) {
    let event = json!({ "kind": "released", "actualAt": at });
    world.record_event(SERVICE, &version, &stage, event).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
}

#[given(regex = r#"^"orders ([^"]+)" was released to "([^"]+)" only$"#)]
async fn released_only(world: &mut Scenario, version: String, stage: String) {
    let event = json!({ "kind": "released" });
    world.record_event(SERVICE, &version, &stage, event).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
}

#[given(regex = r#"^"orders ([^"]+)" is planned for "([^"]+)" on "([^"]+)"$"#)]
async fn planned_on(world: &mut Scenario, version: String, stage: String, date: String) {
    let event = json!({ "kind": "planned", "plannedDate": date });
    world.record_event(SERVICE, &version, &stage, event).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
}

#[when(regex = r#"^I get the service version "orders ([^"]+)"$"#)]
async fn get_version(world: &mut Scenario, version: String) {
    world.read_version(SERVICE, &version).await;
}

#[then(regex = r#"^its releasedAt is "([^"]+)"$"#)]
fn released_at_is(world: &mut Scenario, at: String) {
    assert_eq!(world.body["releasedAt"], at.as_str());
}

#[then(regex = r"^it has no releasedAt$")]
fn no_released_at(world: &mut Scenario) {
    assert!(world.body.get("releasedAt").is_none(), "{:?}", world.body);
}

#[then(regex = r#"^its stage "([^"]+)" is "([^"]+)" with requirement "([^"]+)"$"#)]
fn stage_is(world: &mut Scenario, stage: String, state: String, requirement: String) {
    let found = world.stage_status(&stage);
    assert_eq!(found["state"], state.as_str());
    assert_eq!(found["requirement"], requirement.as_str());
}

#[then(regex = r#"^its stage "([^"]+)" is "planned" with planned date "([^"]+)"$"#)]
fn stage_planned(world: &mut Scenario, stage: String, date: String) {
    let found = world.stage_status(&stage);
    assert_eq!(found["state"], "planned");
    assert_eq!(found["plannedDate"], date.as_str());
}

// ---- stages.feature ----

#[when(regex = r#"^I list the stages of "shop"$"#)]
async fn list_stages(world: &mut Scenario) {
    world.stages_of(PROJECT).await;
}

#[then(regex = r#"^I see (.+) with positions 1, 2, 3$"#)]
fn stages_with_positions(world: &mut Scenario, list: String) {
    let found: Vec<(String, u64)> = world.body["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|s| {
            (
                s["name"].as_str().unwrap_or_default().to_owned(),
                s["position"].as_u64().unwrap_or_default(),
            )
        })
        .collect();
    let expected: Vec<(String, u64)> = quoted(&list).into_iter().zip(1..).collect();
    assert_eq!(found, expected);
}

#[then(regex = r#"^only "([^"]+)" has releaseOfRecord true$"#)]
async fn only_release_of_record(world: &mut Scenario, stage: String) {
    let found: Vec<Value> = world
        .stages_of(PROJECT)
        .await
        .into_iter()
        .filter(|s| s["releaseOfRecord"] == true)
        .map(|s| s["name"].clone())
        .collect();
    assert_eq!(found, [json!(stage)]);
}

#[when(regex = r#"^I add a stage "([^"]+)" to "shop"$"#)]
async fn add_stage(world: &mut Scenario, name: String) {
    let path = format!("/projects/{}/stages", world.project(PROJECT));
    world
        .call("POST", &path, None, Some(json!({ "name": name })))
        .await;
}

#[then(regex = r#"^"shop" has (\d+) active stages$"#)]
async fn active_stages(world: &mut Scenario, count: usize) {
    assert_eq!(world.stage_names().await.len(), count);
}

#[given(regex = r#"^"shop" has (\d+) active stages$"#)]
async fn fill_stages(world: &mut Scenario, count: usize) {
    for i in world.stage_names().await.len()..count {
        add_stage(world, format!("s{i}")).await;
        assert_eq!(world.status, 201, "{:?}", world.body);
    }
}

#[given(regex = r#"^"orders" has the rule "([^"]+)" mandatory$"#)]
async fn orders_rule(world: &mut Scenario, stage: String) {
    let id = world.stage(&stage);
    world.set_rules(SERVICE, &[(id, "mandatory")]).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[when(regex = r#"^I rename the stage "([^"]+)" to "([^"]+)"$"#)]
async fn rename_stage(world: &mut Scenario, from: String, to: String) {
    world.change_stage(&from, json!({ "name": to })).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    let id = world.stage(&from);
    world.renamed_stage = id.clone();
    world.stage_ids.insert((PROJECT.to_owned(), to), id);
}

#[then(regex = r"^the stage keeps its ID$")]
fn keeps_id(world: &mut Scenario) {
    assert_eq!(world.body["id"], world.renamed_stage.as_str());
}

#[then(regex = r#"^"orders ([^"]+)" is released at stage "([^"]+)" at "([^"]+)"$"#)]
async fn is_released_at(world: &mut Scenario, version: String, stage: String, at: String) {
    world.read_version(SERVICE, &version).await;
    let found = world.stage_status(&stage);
    assert_eq!(found["state"], "released");
    assert_eq!(found["actualAt"], at.as_str());
}

#[then(regex = r#"^"orders" has the rule "([^"]+)" mandatory$"#)]
async fn still_has_rule(world: &mut Scenario, stage: String) {
    let path = format!("/services/{}/stage-rules", world.service(SERVICE));
    world.call("GET", &path, None, None).await;
    let id = world.stage(&stage);
    let requirement = world.body["items"]
        .as_array()
        .and_then(|all| all.iter().find(|r| r["stageId"] == id.as_str()))
        .map(|r| r["requirement"].clone());
    assert_eq!(requirement, Some(json!("mandatory")));
}

#[when(regex = r#"^I reorder the stages of "shop" to (.+)$"#)]
async fn reorder(world: &mut Scenario, order: String) {
    let mut ids: Vec<String> = quoted(&order).iter().map(|n| world.stage(n)).collect();
    if order.ends_with("a foreign stage") {
        world
            .create_project("other", json!({ "stages": ["x"] }))
            .await;
        let foreign = world.stages_of("other").await;
        ids.push(foreign[0]["id"].as_str().unwrap_or_default().to_owned());
    }
    let path = format!("/projects/{}/stage-order", world.project(PROJECT));
    world
        .call("PUT", &path, None, Some(json!({ "stageIds": ids })))
        .await;
}

#[then(regex = r#"^listing the stages of "shop" gives (.+)$"#)]
async fn stages_are(world: &mut Scenario, list: String) {
    assert_eq!(world.stage_names().await, quoted(&list));
}

#[then(regex = r"^the stage order is unchanged$")]
async fn order_unchanged(world: &mut Scenario) {
    assert_eq!(world.stage_names().await, ["int", "alpha", "prod"]);
}

#[given(regex = r#"^"orders ([^"]+)" has release time "([^"]+)"$"#)]
#[then(regex = r#"^"orders ([^"]+)" has release time "([^"]+)"$"#)]
async fn release_time(world: &mut Scenario, version: String, at: String) {
    world.read_version(SERVICE, &version).await;
    assert_eq!(world.body["releasedAt"], at.as_str());
}

#[when(regex = r#"^I set releaseOfRecord on stage "([^"]+)"$"#)]
async fn set_record(world: &mut Scenario, stage: String) {
    world
        .change_stage(&stage, json!({ "releaseOfRecord": true }))
        .await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[then(regex = r#"^"orders ([^"]+)" has no release time$"#)]
async fn no_release_time(world: &mut Scenario, version: String) {
    world.read_version(SERVICE, &version).await;
    no_released_at(world);
}

#[when(regex = r#"^I archive the stage "([^"]+)"$"#)]
async fn archive_stage(world: &mut Scenario, stage: String) {
    world
        .change_stage(&stage, json!({ "archived": true }))
        .await;
}

#[then(regex = r#"^"([^"]+)" is still active$"#)]
async fn still_active(world: &mut Scenario, stage: String) {
    assert!(world.stage_names().await.contains(&stage));
}

#[then(regex = r#"^the stage events of "orders ([^"]+)" still include the release at "([^"]+)"$"#)]
async fn events_include(world: &mut Scenario, version: String, stage: String) {
    let id = world.version(SERVICE, &version).await;
    let path = format!("/service-versions/{id}/stage-events");
    world.call("GET", &path, None, None).await;
    let stage = world.stage(&stage);
    let found = world.body["items"].as_array().is_some_and(|all| {
        all.iter()
            .any(|e| e["stageId"] == stage.as_str() && e["kind"] == "released")
    });
    assert!(found, "{:?}", world.body);
}

#[then(regex = r#"^recording a "planned" event for "orders ([^"]+)" at "([^"]+)" gets (\d+)$"#)]
async fn planned_is_refused(world: &mut Scenario, version: String, stage: String, status: u16) {
    let event = json!({ "kind": "planned", "plannedDate": "2027-04-01" });
    world.record_event(SERVICE, &version, &stage, event).await;
    assert_eq!(world.status, status, "{:?}", world.body);
}
