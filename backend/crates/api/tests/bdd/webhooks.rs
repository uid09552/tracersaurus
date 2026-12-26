//! Steps of `webhooks.feature`: webhooks of a project and the deliveries that
//! releases, rollbacks and corrections store. The secret derivation and the
//! database are stood in for; both are tested on their own.

use std::sync::Arc;

use cucumber::{given, then, when};
use serde_json::{Value, json};
use tracersaurus_application::webhooks::{SigningSecret, SigningSecrets, Webhooks};
use tracersaurus_domain::{TenantId, WebhookPolicy};

use super::{Quiet, Scenario, set_role};

const PROJECT: &str = "shop";
const ALL: [&str; 3] = [
    "release.recorded",
    "release.rolledBack",
    "release.corrected",
];
const URL: &str = "https://hooks.example.com/t/abc";

struct Secrets;

impl SigningSecrets for Secrets {
    fn secret(&self, _: &TenantId, webhook_id: &str) -> Option<SigningSecret> {
        Some(SigningSecret::new(format!("whsec_{webhook_id}")))
    }
}

pub fn use_cases(world: &Scenario) -> Arc<Webhooks> {
    let policy =
        WebhookPolicy::new(&world.webhook_hosts, &[]).unwrap_or_else(|e| unreachable!("{e}"));
    Arc::new(Webhooks::new(
        world.store.clone(),
        Arc::new(policy),
        Arc::new(Secrets),
        world.clock.clone(),
        Arc::new(Quiet),
    ))
}

impl Scenario {
    /// "shop" with the stage "prod", made by a user of acme whoever the
    /// scenario's caller is.
    async fn shop(&mut self) -> String {
        if !self.project_ids.contains_key(PROJECT) {
            let caller = (self.role, self.tenant, self.api_key);
            set_role(self, "user".to_owned(), "acme".to_owned());
            self.api_key = false;
            self.call(
                "POST",
                "/projects",
                None,
                Some(json!({ "name": PROJECT, "stages": ["prod"] })),
            )
            .await;
            assert_eq!(self.status, 201, "{:?}", self.body);
            let id = self.body["id"].as_str().unwrap_or_default().to_owned();
            self.project_ids.insert(PROJECT.to_owned(), id);
            (self.role, self.tenant, self.api_key) = caller;
        }
        self.project(PROJECT)
    }

    async fn create_webhook(&mut self, name: &str, url: &str, events: &[&str]) {
        let path = format!("/projects/{}/webhooks", self.shop().await);
        let body = json!({ "name": name, "url": url, "events": events });
        self.call("POST", &path, None, Some(body)).await;
    }

    async fn active_webhook(&mut self, events: &[&str]) {
        self.create_webhook("relay", URL, events).await;
        assert_eq!(self.status, 201, "{:?}", self.body);
        let id = self.body["webhook"]["id"].as_str().unwrap_or_default();
        self.webhook_id = id.to_owned();
    }

    /// The deliveries of the scenario's webhook; leaves the last answer alone.
    async fn deliveries(&mut self) -> Vec<Value> {
        let kept = (self.status, self.body.clone());
        let path = format!("/webhooks/{}/deliveries", self.webhook_id);
        self.call("GET", &path, None, None).await;
        assert_eq!(self.status, 200, "{:?}", self.body);
        let items = self.body["items"].as_array().cloned().unwrap_or_default();
        (self.status, self.body) = kept;
        items
    }

    /// `POST /releases` for prod; remembers the version.
    async fn register_prod(&mut self, version: &str) {
        self.shop().await;
        let body = json!({
            "project": PROJECT, "service": "orders", "version": version, "stage": "prod",
        });
        self.call("POST", "/releases", None, Some(body)).await;
        assert!(self.status < 300, "{:?}", self.body);
        let id = self.body["id"].as_str().unwrap_or_default().to_owned();
        self.version_ids.insert(format!("orders {version}"), id);
    }

    /// A stage event at prod that supersedes the recorded release.
    async fn supersede_release(&mut self, mut event: Value) {
        let version = self.version_ids["orders 2.5.0"].clone();
        let path = format!("/service-versions/{version}/stage-events");
        self.call("GET", &path, None, None).await;
        let release = self.body["items"][0].clone();
        assert_eq!(release["kind"], "released", "{:?}", self.body);
        event["stageId"] = release["stageId"].clone();
        event["supersedes"] = release["id"].clone();
        event["reason"] = json!("entered wrongly");
        self.call("POST", &path, None, Some(event)).await;
        assert_eq!(self.status, 201, "{:?}", self.body);
    }
}

#[given(regex = r#"^the operator allows the webhook host "([^"]+)"$"#)]
fn allows_host(world: &mut Scenario, host: String) {
    world.webhook_hosts = vec![host];
}

#[given(regex = r"^the operator allows no webhook host$")]
fn allows_none(world: &mut Scenario) {
    world.webhook_hosts = Vec::new();
}

#[given(regex = r#"^I am a "(user|viewer)" of tenant "(acme|globex)" in a session$"#)]
fn in_a_session(world: &mut Scenario, role: String, tenant: String) {
    set_role(world, role, tenant);
    world.api_key = false;
}

#[given(regex = r#"^I am a pipeline with an API key of "acme"$"#)]
fn with_a_key(world: &mut Scenario) {
    set_role(world, "user".to_owned(), "acme".to_owned());
    world.api_key = true;
}

#[when(regex = r#"^I create the webhook "([^"]+)" for "([^"]+)" in "shop"$"#)]
async fn create_named(world: &mut Scenario, name: String, url: String) {
    world.create_webhook(&name, &url, &ALL).await;
}

#[when(regex = r#"^I create a webhook in "shop"(?: of tenant "acme")?$"#)]
async fn create_a_webhook(world: &mut Scenario) {
    world.create_webhook("another", URL, &ALL).await;
}

#[when(regex = r#"^I create a webhook for "([^"]+)"$"#)]
async fn create_for(world: &mut Scenario, url: String) {
    world.create_webhook("relay", &url, &ALL).await;
}

#[then(regex = r#"^the response status is (\d+) with a secret starting with "([^"]+)"$"#)]
fn status_with_secret(world: &mut Scenario, status: u16, prefix: String) {
    assert_eq!(world.status, status, "{:?}", world.body);
    let secret = world.body["secret"].as_str().unwrap_or_default();
    assert!(secret.starts_with(&prefix), "{:?}", world.body);
}

#[then(
    regex = r#"^listing the webhooks shows the host "([^"]+)" and neither the address nor the secret$"#
)]
async fn lists_the_host(world: &mut Scenario, host: String) {
    let secret = world.body["secret"].as_str().unwrap_or_default().to_owned();
    let path = format!("/projects/{}/webhooks", world.project(PROJECT));
    world.call("GET", &path, None, None).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    assert_eq!(world.body["items"][0]["host"], host);
    let shown = world.body.to_string();
    assert!(!shown.contains("/t/abc"), "{shown}");
    assert!(!shown.contains(&secret), "{shown}");
}

#[given(regex = r#"^an active webhook for "([^"]+)" in "shop"$"#)]
async fn webhook_for(world: &mut Scenario, event_type: String) {
    world.active_webhook(&[&event_type]).await;
}

#[given(regex = r#"^an active webhook for all types in "shop"$"#)]
async fn webhook_for_all(world: &mut Scenario) {
    world.active_webhook(&ALL).await;
}

#[when(regex = r#"^a pipeline registers "orders ([^"]+)" for "prod" twice$"#)]
async fn registers_twice(world: &mut Scenario, version: String) {
    world.api_key = true;
    world.register_prod(&version).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
    world.register_prod(&version).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    world.api_key = false;
}

#[then(regex = r#"^one delivery of type "([^"]+)" is stored$"#)]
async fn one_delivery(world: &mut Scenario, event_type: String) {
    let found = world.deliveries().await;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["type"], event_type);
    assert_eq!(found[0]["state"], "waiting");
}

#[given(regex = r#"^"orders ([^"]+)" was released to "prod"$"#)]
async fn was_released(world: &mut Scenario, version: String) {
    world.register_prod(&version).await;
}

#[when(regex = r"^I roll it back$")]
async fn roll_back(world: &mut Scenario) {
    let version = world.version_ids["orders 2.5.0"].clone();
    let path = format!("/service-versions/{version}/stage-events");
    world.call("GET", &path, None, None).await;
    let stage = world.body["items"][0]["stageId"].clone();
    let event = json!({ "stageId": stage, "kind": "rolledBack", "reason": "Checkout errors" });
    world.call("POST", &path, None, Some(event)).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
}

#[when(regex = r"^I correct its release time$")]
async fn correct_time(world: &mut Scenario) {
    world
        .supersede_release(json!({ "kind": "released", "actualAt": "2027-02-28T10:00:00Z" }))
        .await;
}

#[when(regex = r"^I supersede its release with a planned event$")]
async fn supersede_with_a_plan(world: &mut Scenario) {
    world
        .supersede_release(json!({ "kind": "planned", "plannedDate": "2027-04-01" }))
        .await;
}

#[then(regex = r#"^one more delivery is stored, of type "([^"]+)"$"#)]
async fn one_more(world: &mut Scenario, event_type: String) {
    let found = world.deliveries().await;
    assert_eq!(found.len(), 2, "{found:?}");
    let types: Vec<&str> = found.iter().filter_map(|d| d["type"].as_str()).collect();
    assert!(types.contains(&"release.recorded"), "{types:?}");
    assert!(types.contains(&event_type.as_str()), "{types:?}");
}

#[then(regex = r#"^the response status is (\d+) with the problem type "([^"]+)"$"#)]
fn status_with_type(world: &mut Scenario, status: u16, slug: String) {
    assert_eq!(world.status, status, "{:?}", world.body);
    assert_eq!(
        world.body["type"],
        format!("https://tracersaurus.dev/problems/{slug}")
    );
}

#[given(regex = r#"^"shop" has (\d+) webhooks$"#)]
async fn has_webhooks(world: &mut Scenario, count: usize) {
    for n in 1..=count {
        world.create_webhook(&format!("relay-{n}"), URL, &ALL).await;
        assert_eq!(world.status, 201, "{:?}", world.body);
    }
}

#[given(regex = r#"^"shop" is archived and has a webhook with deliveries$"#)]
async fn archived_with_webhook(world: &mut Scenario) {
    world.active_webhook(&ALL).await;
    world.register_prod("2.5.0").await;
    assert_eq!(world.deliveries().await.len(), 1);
    let path = format!("/projects/{}", world.project(PROJECT));
    let tag = world.call("GET", &path, None, None).await;
    let archive = json!({ "archived": true });
    world
        .call("PATCH", &path, tag.as_deref(), Some(archive))
        .await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[when(regex = r"^the project is deleted for good$")]
async fn deleted_for_good(world: &mut Scenario) {
    world.delete_project(PROJECT).await;
    assert_eq!(world.status, 204, "{:?}", world.body);
}

/// The jobs are checked against Postgres (infrastructure `tests/webhooks.rs`).
#[then(regex = r"^its webhooks, deliveries and their jobs are gone$")]
async fn webhooks_gone(world: &mut Scenario) {
    for path in [
        format!("/webhooks/{}", world.webhook_id),
        format!("/webhooks/{}/deliveries", world.webhook_id),
    ] {
        world.call("GET", &path, None, None).await;
        assert_eq!(world.status, 404, "{path}");
    }
}
