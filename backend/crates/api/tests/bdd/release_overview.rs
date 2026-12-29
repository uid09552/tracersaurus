//! Steps of `releases.feature`: the releases overview (REQ-REL-001 to 004 and
//! 010). Package resolution is covered against Postgres in
//! `infrastructure/tests/release_overview.rs`; here links are seeded in the store.

use cucumber::{given, then, when};
use serde_json::{Value, json};
use tracersaurus_domain::{TenantId, parse_rfc3339};

use super::{ACME, Scenario, project_with_stages, quoted};

const SHOP: &str = "shop";
const PLATFORM: &str = "platform";
const JANUARY: &str = "from=2027-01-01&to=2027-01-31";

impl Scenario {
    /// Runs as a user of acme, as the given steps write data a viewer cannot.
    fn as_writer(&mut self) -> (tracersaurus_domain::Role, &'static str) {
        let before = (self.role, self.tenant);
        self.role = tracersaurus_domain::Role::User;
        self.tenant = "acme";
        before
    }

    fn restore(&mut self, (role, tenant): (tracersaurus_domain::Role, &'static str)) {
        self.role = role;
        self.tenant = tenant;
    }

    /// The ID of "service version", made on first use. A new service has "qa"
    /// and "prod" mandatory and "dev" optional.
    async fn release(&mut self, name: &str, project: &str) -> String {
        if let Some(id) = self.version_ids.get(name) {
            return id.clone();
        }
        let (service, version) = name
            .split_once(' ')
            .unwrap_or_else(|| unreachable!("no version in {name}"));
        let before = self.as_writer();
        if !self.service_ids.contains_key(service) {
            self.register(project, service, json!({})).await;
            assert_eq!(self.status, 201, "{:?}", self.body);
            let rules: Vec<(String, &str)> = ["qa", "prod"]
                .iter()
                .map(|stage| (self.stage_of(project, stage), "mandatory"))
                .collect();
            self.set_rules(service, &rules).await;
            assert_eq!(self.status, 200, "{:?}", self.body);
        }
        let path = format!("/services/{}/versions/{version}", self.service(service));
        self.call("PUT", &path, None, Some(json!({}))).await;
        assert_eq!(self.status, 201, "{:?}", self.body);
        let id = self.body["id"].as_str().unwrap_or_default().to_owned();
        self.version_ids.insert(name.to_owned(), id.clone());
        self.version_projects.insert(id.clone(), project.to_owned());
        self.restore(before);
        id
    }

    fn stage_of(&self, project: &str, stage: &str) -> String {
        self.stage_ids[&(project.to_owned(), stage.to_owned())].clone()
    }

    async fn plan_event(&mut self, name: &str, stage: &str, mut event: Value) {
        let id = self.release(name, SHOP).await;
        event["stageId"] = json!(self.stage_of(&self.version_projects[&id], stage));
        let before = self.as_writer();
        let path = format!("/service-versions/{id}/stage-events");
        self.call("POST", &path, None, Some(event)).await;
        assert_eq!(self.status, 201, "{:?}", self.body);
        self.restore(before);
    }

    async fn planned(&mut self, name: &str, stage: &str, day: &str) {
        self.plan_event(
            name,
            stage,
            json!({ "kind": "planned", "plannedDate": day }),
        )
        .await;
    }

    async fn released(&mut self, name: &str, stage: &str, day: Option<&str>) {
        let day = day.unwrap_or("2027-01-02");
        let event = json!({ "kind": "released", "actualAt": format!("{day}T12:00:00Z") });
        self.plan_event(name, stage, event).await;
    }

    /// What a table cell says about a stage.
    async fn state(&mut self, name: &str, stage: &str, state: &str) {
        match state {
            "nothing" => {
                self.release(name, SHOP).await;
            }
            "released" => self.released(name, stage, None).await,
            "skipped" => {
                self.plan_event(
                    name,
                    stage,
                    json!({ "kind": "skipped", "reason": "not needed" }),
                )
                .await;
            }
            "released, then rolled back" => {
                self.released(name, stage, None).await;
                let event = json!({ "kind": "rolledBack", "reason": "broken",
                    "actualAt": "2027-01-03T12:00:00Z" });
                self.plan_event(name, stage, event).await;
            }
            planned => {
                let day = quoted(planned)
                    .pop()
                    .unwrap_or_else(|| unreachable!("state {planned}"));
                self.planned(name, stage, &day).await;
            }
        }
    }

    async fn depends(&mut self, from: &str, to: &str, manual: bool, sbom: bool) {
        let from = self.release(from, SHOP).await;
        let to = self.release(to, PLATFORM).await;
        let tenant = TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}"));
        self.store.link(&tenant, &from, &to, manual, sbom);
    }

    async fn get_release(&mut self, name: &str) {
        let id = self.release(name, SHOP).await;
        self.call("GET", &format!("/releases/{id}"), None, None)
            .await;
    }

    async fn list_releases(&mut self, query: &str) {
        self.call("GET", &format!("/releases?{query}"), None, None)
            .await;
    }

    fn items(&self) -> Vec<Value> {
        assert_eq!(self.status, 200, "{:?}", self.body);
        self.body["items"].as_array().cloned().unwrap_or_default()
    }

    async fn mcp(&mut self, tool: &str, arguments: Value) {
        let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments}});
        let answer = self.post_mcp(message).await;
        let result = &answer["result"]["structuredContent"];
        self.status =
            u16::try_from(result["status"].as_u64().unwrap_or_default()).unwrap_or_default();
        self.body = result["data"].clone();
        self.raw = answer.to_string();
    }
}

/// "service version" of each item, in order.
fn named(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .map(|i| {
            let v = i.get("serviceVersion").unwrap_or(i);
            format!(
                "{} {}",
                v["serviceName"].as_str().unwrap_or_default(),
                v["version"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

#[given(regex = r#"^today is "([^"]+)" \(UTC\)$"#)]
fn today_is(world: &mut Scenario, day: String) {
    let now = parse_rfc3339(&format!("{day}T10:00:00Z"))
        .unwrap_or_else(|| unreachable!("not a date: {day}"));
    world.clock.set(now);
}

#[given(
    regex = r#"^the projects "shop" and "platform" have the stages (.+ with "prod" as release-of-record)$"#
)]
async fn two_projects(world: &mut Scenario, stages: String) {
    let before = world.as_writer();
    for project in [SHOP, PLATFORM] {
        project_with_stages(world, project.to_owned(), stages.clone()).await;
    }
    world.restore(before);
}

#[given(regex = r#"^for every service "qa" and "prod" are mandatory and "dev" is optional$"#)]
fn rules_of_every_service(_: &mut Scenario) {
    // Set when a step first makes the service.
}

#[given(
    regex = r#"^"([^"]+)" was released to "qa" on "([^"]+)" and is planned for "prod" on "([^"]+)"$"#
)]
async fn released_and_planned(world: &mut Scenario, name: String, on: String, day: String) {
    world.released(&name, "qa", Some(&on)).await;
    world.planned(&name, "prod", &day).await;
}

#[given(regex = r#"^"(checkout|cart) ([^"]+)" is planned for "prod" on "([^"]+)"$"#)]
async fn planned_prod(world: &mut Scenario, service: String, version: String, day: String) {
    world
        .planned(&format!("{service} {version}"), "prod", &day)
        .await;
}

#[given(regex = r#"^the archived version "([^"]+)" is planned for "prod" on "([^"]+)"$"#)]
async fn archived_and_planned(world: &mut Scenario, name: String, day: String) {
    world.planned(&name, "prod", &day).await;
    let id = world.release(&name, SHOP).await;
    let before = world.as_writer();
    let path = format!("/service-versions/{id}");
    let tag = world.call("GET", &path, None, None).await;
    let change = json!({ "archived": true });
    world
        .call("PATCH", &path, tag.as_deref(), Some(change))
        .await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    world.restore(before);
}

#[given(regex = r#"^"([^"]+)" of "([^"]+)" is planned for "([^"]+)" on "([^"]+)"$"#)]
async fn planned_in_project(
    world: &mut Scenario,
    name: String,
    project: String,
    stage: String,
    day: String,
) {
    world.release(&name, &project).await;
    world.planned(&name, &stage, &day).await;
}

#[given(regex = r#"^(\d+) releases planned for "prod" on "([^"]+)"$"#)]
async fn many_planned(world: &mut Scenario, count: usize, day: String) {
    for n in 0..count {
        world
            .planned(&format!("checkout 3.{n}.0"), "prod", &day)
            .await;
    }
}

#[given(regex = r#"^"([^"]+)" has at "dev" (.+), at "qa" (.+) and at "prod" (.+)$"#)]
async fn has_at_three(world: &mut Scenario, name: String, dev: String, qa: String, prod: String) {
    world.state(&name, "dev", &dev).await;
    world.state(&name, "qa", &qa).await;
    world.state(&name, "prod", &prod).await;
}

#[given(regex = r#"^for the service "([^"]+)" every stage is optional$"#)]
async fn all_optional(world: &mut Scenario, service: String) {
    world.release(&format!("{service} 3.4.0"), SHOP).await;
    let before = world.as_writer();
    world.set_rules(&service, &[]).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    world.restore(before);
}

#[given(regex = r#"^"([^"]+)" was released to "(dev|prod)" only$"#)]
async fn released_only(world: &mut Scenario, name: String, stage: String) {
    let project = if name.starts_with("auth ") {
        PLATFORM
    } else {
        SHOP
    };
    world.release(&name, project).await;
    world.released(&name, &stage, None).await;
}

#[given(
    regex = r#"^in January 2027 there are 2 overdue and 1 released release, and open ones due on "([^"]+)", "([^"]+)" and "([^"]+)"$"#
)]
async fn mixed_releases(world: &mut Scenario, a: String, b: String, c: String) {
    for name in ["checkout 1.0.0", "checkout 1.1.0"] {
        world.planned(name, "prod", "2027-01-02").await;
    }
    world.released("checkout 2.0.0", "qa", None).await;
    world.released("checkout 2.0.0", "prod", None).await;
    for (n, day) in [a, b, c].iter().enumerate() {
        world
            .planned(&format!("checkout 3.{n}.0"), "prod", day)
            .await;
    }
}

#[given(
    regex = r#"^"([^"]+)" is planned for "prod" on "([^"]+)" and depends on "([^"]+)" of "platform"$"#
)]
async fn planned_and_depends(world: &mut Scenario, name: String, day: String, other: String) {
    world.planned(&name, "prod", &day).await;
    world.depends(&name, &other, true, false).await;
}

#[given(regex = r#"^"([^"]+)" has at "prod" (.+)$"#)]
async fn has_at_prod(world: &mut Scenario, name: String, state: String) {
    world.state(&name, "prod", &state).await;
}

#[given(
    regex = r#"^"([^"]+)" is planned for "(dev|qa)" on "([^"]+)" and depends on "([^"]+)" of "platform"$"#
)]
async fn planned_elsewhere(
    world: &mut Scenario,
    name: String,
    stage: String,
    day: String,
    other: String,
) {
    world.planned(&name, &stage, &day).await;
    world.depends(&name, &other, true, false).await;
}

#[given(
    regex = r#"^"([^"]+)" is planned for "a stage "platform" lacks" on "([^"]+)" and depends on "([^"]+)" of "platform"$"#
)]
async fn planned_at_an_own_stage(world: &mut Scenario, name: String, day: String, other: String) {
    let before = world.as_writer();
    let path = format!("/projects/{}/stages", world.project(SHOP));
    world
        .call("POST", &path, None, Some(json!({ "name": "load" })))
        .await;
    assert_eq!(world.status, 201, "{:?}", world.body);
    let id = world.body["id"].as_str().unwrap_or_default().to_owned();
    world
        .stage_ids
        .insert((SHOP.to_owned(), "load".to_owned()), id);
    world.restore(before);
    world.planned(&name, "load", &day).await;
    world.depends(&name, &other, true, false).await;
}

#[given(
    regex = r#"^"([^"]+)" is planned for "qa" on "([^"]+)" and for "prod" on "([^"]+)" and depends on "([^"]+)"$"#
)]
async fn planned_twice_and_depends(
    world: &mut Scenario,
    name: String,
    qa: String,
    prod: String,
    other: String,
) {
    world.planned(&name, "qa", &qa).await;
    world.planned(&name, "prod", &prod).await;
    world.depends(&name, &other, true, false).await;
}

#[given(regex = r#"^"([^"]+)" is planned for "qa" on "([^"]+)" and for "prod" on "([^"]+)"$"#)]
async fn planned_twice(world: &mut Scenario, name: String, qa: String, prod: String) {
    world.planned(&name, "qa", &qa).await;
    world.planned(&name, "prod", &prod).await;
}

#[given(regex = r#"^"([^"]+)" depends on "([^"]+)", by hand and by its SBOM$"#)]
async fn depends_both_ways(world: &mut Scenario, name: String, other: String) {
    world.depends(&name, &other, true, true).await;
}

#[given(regex = r#"^"([^"]+)" depends on the archived version "([^"]+)"$"#)]
async fn depends_on_archived(world: &mut Scenario, name: String, other: String) {
    world.depends(&name, &other, true, false).await;
    let id = world.release(&other, PLATFORM).await;
    let before = world.as_writer();
    let path = format!("/service-versions/{id}");
    let tag = world.call("GET", &path, None, None).await;
    let change = json!({ "archived": true });
    world
        .call("PATCH", &path, tag.as_deref(), Some(change))
        .await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    world.restore(before);
}

#[given(regex = r#"^"([^"]+)" depends on "([^"]+)"$"#)]
async fn depends_by_hand(world: &mut Scenario, name: String, other: String) {
    world.depends(&name, &other, true, false).await;
}

#[given(regex = r#"^"([^"]+)" depends on the package "([^"]+)"$"#)]
fn depends_on_package(_: &mut Scenario, _name: String, _purl: String) {
    // A third-party package is no release; the store holds links between releases only.
}

#[given(regex = r#"^(\d+) releases depend on "([^"]+)"$"#)]
async fn many_dependents(world: &mut Scenario, count: usize, other: String) {
    for n in 0..count {
        world
            .depends(&format!("checkout 3.{n}.0"), &other, true, false)
            .await;
    }
}

#[when(regex = r#"^I list the releases from "([^"]+)" to "([^"]+)"$"#)]
async fn list_range(world: &mut Scenario, from: String, to: String) {
    world.list_releases(&format!("from={from}&to={to}")).await;
}

#[when(
    regex = r"^I list the releases of January 2027 with (nothing else|sort|project|stage|q|status) ?(.*)$"
)]
async fn list_with(world: &mut Scenario, filter: String, rest: String) {
    let values = quoted(&rest);
    let extra = match filter.as_str() {
        "nothing else" => String::new(),
        "sort" => format!("&sort={}", values[0]),
        "project" => format!("&projectId={}", world.project(&values[0])),
        "stage" => format!("&stageId={}", world.stage_of(&values[1], &values[0])),
        other => format!("&{other}={}", values[0]),
    };
    world.list_releases(&format!("{JANUARY}{extra}")).await;
}

#[when(regex = r"^I list the releases of January 2027 two at a time$")]
async fn list_in_pages(world: &mut Scenario) {
    world.list_releases(&format!("{JANUARY}&limit=2")).await;
    let mut seen = named(&world.items());
    world.cursor = world.body["nextCursor"]
        .as_str()
        .unwrap_or_else(|| unreachable!("one page only: {}", world.body))
        .to_owned();
    let cursor = world.cursor.clone();
    world
        .list_releases(&format!("{JANUARY}&limit=2&cursor={cursor}"))
        .await;
    assert!(world.body.get("nextCursor").is_none(), "{}", world.body);
    seen.extend(named(&world.items()));
    world.seen = seen;
}

#[when(regex = r#"^I use the cursor of the first page with status "([^"]+)"$"#)]
async fn cursor_with_status(world: &mut Scenario, status: String) {
    let cursor = world.cursor.clone();
    world
        .list_releases(&format!(
            "{JANUARY}&limit=2&status={status}&cursor={cursor}"
        ))
        .await;
}

#[when(regex = r#"^I get the release "([^"]+)"$"#)]
async fn get_the_release(world: &mut Scenario, name: String) {
    world.get_release(&name).await;
}

#[when(regex = r#"^I ask over (REST|MCP) for the release "([^"]+)" of tenant "acme"$"#)]
async fn ask_over(world: &mut Scenario, way: String, name: String) {
    world.release(&name, SHOP).await;
    world.planned(&name, "prod", "2027-01-08").await;
    world.depends(&name, "auth 2.8.0", true, false).await;
    if way == "REST" {
        world.get_release(&name).await;
    } else {
        let id = world.release(&name, SHOP).await;
        world
            .mcp("get_release", json!({ "serviceVersionId": id }))
            .await;
    }
}

#[when(regex = r"^I list the releases of January 2027 over (REST|MCP)$")]
async fn list_over(world: &mut Scenario, way: String) {
    if way == "REST" {
        world.list_releases(JANUARY).await;
        world.raw = world.body.to_string();
    } else {
        let range = json!({ "from": "2027-01-01", "to": "2027-01-31" });
        world.mcp("list_releases", range).await;
    }
}

#[then(regex = r#"^I see only "([^"]+)", once, with the stages (.+)$"#)]
fn sees_only(world: &mut Scenario, name: String, stages: String) {
    let items = world.items();
    assert_eq!(named(&items), [name]);
    let found: Vec<&str> = items[0]["stages"]
        .as_array()
        .map(|all| all.iter().filter_map(|s| s["stageName"].as_str()).collect())
        .unwrap_or_default();
    assert_eq!(found, quoted(&stages));
}

#[then(regex = r#"^its next stage is "([^"]+)" on "([^"]+)"$"#)]
fn next_stage_is(world: &mut Scenario, stage: String, day: String) {
    let next = &world.items()[0]["nextStage"];
    assert_eq!(next["stageName"], stage.as_str());
    assert_eq!(next["plannedDate"], day.as_str());
}

#[then(regex = r#"^I see (".+") in this order$"#)]
fn sees_in_this_order(world: &mut Scenario, list: String) {
    assert_eq!(named(&world.items()), quoted(&list));
}

#[then(regex = r"^I see every release once in two pages$")]
fn every_release_once(world: &mut Scenario) {
    let mut seen = world.seen.clone();
    seen.sort();
    assert_eq!(seen, ["checkout 3.0.0", "checkout 3.1.0", "checkout 3.2.0"]);
}

#[then(regex = r#"^its status is "([^"]+)"$"#)]
async fn status_of_the_release(world: &mut Scenario, status: String) {
    world.get_release("checkout 3.4.0").await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    assert_eq!(world.body["release"]["status"], status.as_str());
}

#[then(regex = r#"^"([^"]+)" has the status "([^"]+)" and "([^"]+)" the status "([^"]+)"$"#)]
async fn two_statuses(
    world: &mut Scenario,
    first: String,
    of_first: String,
    second: String,
    of_second: String,
) {
    for (name, status) in [(first, of_first), (second, of_second)] {
        world.get_release(&name).await;
        assert_eq!(world.status, 200, "{:?}", world.body);
        assert_eq!(world.body["release"]["status"], status.as_str(), "{name}");
    }
}

#[then(regex = r"^I see (\d+) entries$")]
fn sees_entries(world: &mut Scenario, count: usize) {
    assert_eq!(world.items().len(), count);
}

#[then(regex = r"^the counts are open (\d+), overdue (\d+), due soon (\d+) and released (\d+)$")]
fn counts_are(world: &mut Scenario, open: u32, overdue: u32, due_soon: u32, released: u32) {
    assert_eq!(
        world.body["counts"],
        json!({ "open": open, "overdue": overdue, "dueSoon": due_soon, "released": released })
    );
}

#[then(regex = r#"^the link has the state "([^"]+)" and at risk is (true|false)$"#)]
async fn link_and_risk(world: &mut Scenario, state: String, risk: bool) {
    world.get_release("checkout 3.4.0").await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    assert_eq!(world.body["upstream"][0]["state"], state.as_str());
    assert_eq!(world.body["release"]["atRisk"], risk);
}

#[then(regex = r#"^the link has the state "([^"]+)"$"#)]
async fn link_state_is(world: &mut Scenario, state: String) {
    world.get_release("checkout 3.4.0").await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    assert_eq!(world.body["upstream"][0]["state"], state.as_str());
}

#[then(regex = r#"^the link has the state "([^"]+)" and names "([^"]+)" with "([^"]+)"$"#)]
async fn link_names(world: &mut Scenario, state: String, stage: String, day: String) {
    world.get_release("checkout 3.4.0").await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    let link = &world.body["upstream"][0];
    assert_eq!(link["state"], state.as_str());
    assert_eq!(link["stageName"], stage.as_str());
    assert_eq!(link["plannedDate"], day.as_str());
}

#[then(
    regex = r#"^upstream is "([^"]+)" with the origins "manual" and "sbom", and "([^"]+)" as withdrawn without a state$"#
)]
fn upstream_is(world: &mut Scenario, first: String, gone: String) {
    assert_eq!(world.status, 200, "{:?}", world.body);
    let links = world.body["upstream"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(named(&links), [first, gone]);
    assert_eq!(links[0]["sources"], json!(["manual", "sbom"]));
    assert_eq!(links[1]["withdrawn"], true);
    assert!(links[1].get("state").is_none(), "{}", links[1]);
}

#[then(regex = r#"^downstream is only "([^"]+)"$"#)]
fn downstream_is(world: &mut Scenario, name: String) {
    let links = world.body["downstream"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(named(&links), [name]);
}

#[then(regex = r"^downstream has (\d+) entries and the answer says that links were cut$")]
fn downstream_cut(world: &mut Scenario, count: usize) {
    assert_eq!(world.status, 200, "{:?}", world.body);
    assert_eq!(
        world.body["downstream"].as_array().map(Vec::len),
        Some(count)
    );
    assert_eq!(world.body["release"]["linksTruncated"], true);
}

#[then(regex = r"^it is not found$")]
fn not_found(world: &mut Scenario) {
    assert_eq!(world.status, 404, "{:?}", world.body);
}

#[then(regex = r#"^no release, linked release or count comes from tenant "acme"$"#)]
fn nothing_of_acme(world: &mut Scenario) {
    assert!(world.items().is_empty(), "{:?}", world.body);
    assert_eq!(
        world.body["counts"],
        json!({ "open": 0, "overdue": 0, "dueSoon": 0, "released": 0 })
    );
    for id in world.version_ids.values() {
        assert!(!world.raw.contains(id), "{}", world.raw);
    }
}
