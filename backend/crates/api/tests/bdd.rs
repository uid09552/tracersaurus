//! Runs the Given/When/Then scenarios in `docs/requirements/features/` against the REST router
//! with in-memory stores (ADR 0014). Only the features listed in `FEATURES` have steps yet;
//! a step without an implementation fails the run, so a listed feature is never half-covered.

use std::{collections::HashMap, fmt, sync::Arc, time::SystemTime};

use axum::{Router, body::Body, http::Request};
use cucumber::{World, given, then, when};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, project_routes, router_observed, service_routes, stage_routes,
    stage_rule_routes, v1,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness},
    projects::Projects,
    services::Services,
    stage_rules::StageRules,
    stages::Stages,
    testing::InMemoryProjects,
};
use tracersaurus_domain::{Role, TenantId, TenantName};

const FEATURES: &[&str] = &["../../../docs/requirements/features/services.feature"];
const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";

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

#[derive(World)]
#[world(init = Self::new)]
struct Scenario {
    projects: Arc<Projects>,
    services: Arc<Services>,
    stages: Arc<Stages>,
    rules: Arc<StageRules>,
    role: Role,
    /// Project name to ID.
    project_ids: HashMap<String, String>,
    /// (project name, stage name) to stage ID.
    stage_ids: HashMap<(String, String), String>,
    /// Service name to (project name, service ID); a scenario never reuses a name across projects.
    service_ids: HashMap<String, String>,
    status: u16,
    body: Value,
}

impl fmt::Debug for Scenario {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scenario")
            .field("status", &self.status)
            .field("body", &self.body)
            .finish_non_exhaustive()
    }
}

impl Scenario {
    fn new() -> Self {
        let store = Arc::new(InMemoryProjects::default());
        let clock = Arc::new(FixedClock(
            SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000),
        ));
        Self {
            projects: Arc::new(Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))),
            services: Arc::new(Services::new(store.clone(), clock.clone(), Arc::new(Quiet))),
            stages: Arc::new(Stages::new(store.clone(), clock, Arc::new(Quiet))),
            rules: Arc::new(StageRules::new(store, Arc::new(Quiet))),
            role: Role::User,
            project_ids: HashMap::new(),
            stage_ids: HashMap::new(),
            service_ids: HashMap::new(),
            status: 0,
            body: Value::Null,
        }
    }

    fn app(&self) -> Router {
        let context = AuthContext {
            method: AuthMethod::Dev,
            tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
            tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
            user_id: "user-1".to_owned(),
            subject: "sub".to_owned(),
            display_name: "Release Manager".to_owned(),
            role: self.role,
            api_key_id: None,
        };
        router_observed(
            Limits::default(),
            Arc::new(Ready),
            v1(
                Authentication::Dev(Box::new(context)),
                project_routes(self.projects.clone())
                    .merge(service_routes(self.services.clone()))
                    .merge(stage_routes(self.stages.clone()))
                    .merge(stage_rule_routes(self.rules.clone())),
            ),
            Arc::new(Metrics::new()),
        )
    }

    /// Sends a request; returns status, ETag and body, and remembers status and body.
    async fn call(
        &mut self,
        method: &str,
        path: &str,
        if_match: Option<&str>,
        body: Option<Value>,
    ) -> Option<String> {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("/api/v1{path}"));
        if body.is_some() {
            request = request.header("content-type", "application/json");
        }
        if let Some(tag) = if_match {
            request = request.header("if-match", tag);
        }
        let payload = body.map(|b| b.to_string()).unwrap_or_default();
        let request = request
            .body(Body::from(payload))
            .unwrap_or_else(|e| unreachable!("{e}"));
        let response = self
            .app()
            .oneshot(request)
            .await
            .unwrap_or_else(|e| unreachable!("{e}"));
        self.status = response.status().as_u16();
        let etag = response
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap_or_else(|e| unreachable!("{e}"))
            .to_bytes();
        self.body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        etag
    }

    fn project(&self, name: &str) -> String {
        self.project_ids
            .get(name)
            .cloned()
            .unwrap_or_else(|| unreachable!("unknown project {name}"))
    }

    async fn register(&mut self, project: &str, service: &str, extra: Value) {
        let mut body = json!({ "name": service });
        if let (Some(map), Some(more)) = (body.as_object_mut(), extra.as_object()) {
            map.extend(more.clone());
        }
        let path = format!("/projects/{}/services", self.project(project));
        self.call("POST", &path, None, Some(body)).await;
        if self.status == 201 {
            let id = self.body["id"].as_str().unwrap_or_default().to_owned();
            self.service_ids.insert(service.to_owned(), id);
        }
    }

    fn service(&self, name: &str) -> String {
        self.service_ids
            .get(name)
            .cloned()
            .unwrap_or_else(|| unreachable!("unknown service {name}"))
    }

    async fn set_rules(&mut self, service: &str, rules: &[(String, &str)]) {
        let path = format!("/services/{}/stage-rules", self.service(service));
        let tag = self.call("GET", &path, None, None).await;
        let items: Vec<Value> = rules
            .iter()
            .map(|(stage, requirement)| json!({ "stageId": stage, "requirement": requirement }))
            .collect();
        self.call(
            "PUT",
            &path,
            tag.as_deref(),
            Some(json!({ "items": items })),
        )
        .await;
    }
}

/// The text between double quotes, in order: `"a", "b" and "c"` gives `a`, `b`, `c`.
fn quoted(text: &str) -> Vec<String> {
    text.split('"')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

#[given(regex = r#"^I am a "(user|viewer)" of tenant "acme"$"#)]
fn set_role(world: &mut Scenario, role: String) {
    world.role = if role == "user" {
        Role::User
    } else {
        Role::Viewer
    };
}

#[given(regex = r#"^the project "([^"]+)" has stages (.+)$"#)]
async fn project_with_stages(world: &mut Scenario, name: String, stages: String) {
    let wanted = quoted(&stages);
    world
        .call(
            "POST",
            "/projects",
            None,
            Some(json!({ "name": name, "stages": wanted })),
        )
        .await;
    assert_eq!(world.status, 201, "{:?}", world.body);
    let id = world.body["id"].as_str().unwrap_or_default().to_owned();
    world
        .call("GET", &format!("/projects/{id}/stages"), None, None)
        .await;
    for stage in world.body["items"].as_array().cloned().unwrap_or_default() {
        world.stage_ids.insert(
            (
                name.clone(),
                stage["name"].as_str().unwrap_or_default().to_owned(),
            ),
            stage["id"].as_str().unwrap_or_default().to_owned(),
        );
    }
    world.project_ids.insert(name, id);
}

#[given(regex = r#"^the service "([^"]+)" exists in "([^"]+)"$"#)]
async fn service_exists(world: &mut Scenario, service: String, project: String) {
    world.register(&project, &service, json!({})).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
}

#[given(regex = r#"^"([^"]+)" has services (.+)$"#)]
async fn services_with_tags(world: &mut Scenario, project: String, list: String) {
    for pair in quoted(&list).chunks(2) {
        let (name, tag) = (&pair[0], &pair[1]);
        let (key, value) = tag.split_once('=').unwrap_or((tag, ""));
        world
            .register(&project, name, json!({ "tags": { key: value } }))
            .await;
        assert_eq!(world.status, 201, "{:?}", world.body);
    }
}

#[given(regex = r#"^the service "([^"]+)" in "([^"]+)" has the rule "([^"]+)" mandatory$"#)]
async fn service_with_rule(world: &mut Scenario, service: String, project: String, stage: String) {
    world.register(&project, &service, json!({})).await;
    let id = world.stage_ids[&(project, stage)].clone();
    world.set_rules(&service, &[(id, "mandatory")]).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[when(
    regex = r#"^I register the service "([^"]+)" in "([^"]+)" with tag "([^"=]+)=([^"]+)" and purl "([^"]+)"$"#
)]
async fn register_with_tag_and_purl(
    world: &mut Scenario,
    service: String,
    project: String,
    key: String,
    value: String,
    purl: String,
) {
    world
        .register(
            &project,
            &service,
            json!({ "tags": { key: value }, "purl": purl }),
        )
        .await;
}

#[when(regex = r#"^I register the service "([^"]+)" in "([^"]+)" with purl "([^"]+)"$"#)]
async fn register_with_purl(world: &mut Scenario, service: String, project: String, purl: String) {
    world
        .register(&project, &service, json!({ "purl": purl }))
        .await;
}

#[when(regex = r#"^I register the service "([^"]+)" in "([^"]+)"$"#)]
async fn register_plain(world: &mut Scenario, service: String, project: String) {
    world.register(&project, &service, json!({})).await;
}

#[when(regex = r#"^I register the service "([^"]+)" in "([^"]+)" with tag key "([^"]+)"$"#)]
async fn register_with_bad_key(
    world: &mut Scenario,
    service: String,
    project: String,
    key: String,
) {
    world
        .register(&project, &service, json!({ "tags": { key: "x" } }))
        .await;
}

#[when(
    regex = r#"^I register the service "([^"]+)" in "([^"]+)" with a tag value of (\d+) characters$"#
)]
async fn register_with_long_value(
    world: &mut Scenario,
    service: String,
    project: String,
    length: usize,
) {
    world
        .register(
            &project,
            &service,
            json!({ "tags": { "team": "x".repeat(length) } }),
        )
        .await;
}

#[when(regex = r#"^I register the service "([^"]+)" in "([^"]+)" with (\d+) tags$"#)]
async fn register_with_many_tags(world: &mut Scenario, service: String, project: String, n: usize) {
    let tags: serde_json::Map<String, Value> =
        (0..n).map(|i| (format!("k{i}"), json!("v"))).collect();
    world
        .register(&project, &service, json!({ "tags": tags }))
        .await;
}

#[when(regex = r#"^I list services of "([^"]+)" with (q|name|tag) "([^"]+)"$"#)]
async fn list_services(world: &mut Scenario, project: String, filter: String, value: String) {
    let path = format!(
        "/projects/{}/services?{filter}={value}",
        world.project(&project)
    );
    world.call("GET", &path, None, None).await;
}

#[when(regex = r#"^I get the stage rules of "([^"]+)"$"#)]
async fn get_rules(world: &mut Scenario, service: String) {
    let path = format!("/services/{}/stage-rules", world.service(&service));
    world.call("GET", &path, None, None).await;
}

#[when(regex = r#"^I set the stage rules of "([^"]+)" to "([^"]+)" mandatory$"#)]
async fn set_rules(world: &mut Scenario, service: String, stage: String) {
    let id = world.stage_ids[&("shop".to_owned(), stage)].clone();
    world.set_rules(&service, &[(id, "mandatory")]).await;
}

#[when(
    regex = r#"^I set the stage rules of "([^"]+)" in "([^"]+)" to the stage "([^"]+)" of "([^"]+)" mandatory$"#
)]
async fn set_foreign_rule(
    world: &mut Scenario,
    service: String,
    _project: String,
    stage: String,
    other: String,
) {
    let id = world.stage_ids[&(other, stage)].clone();
    world.set_rules(&service, &[(id, "mandatory")]).await;
}

#[then(regex = r"^the response status is (\d+)$")]
fn status_is(world: &mut Scenario, status: u16) {
    assert_eq!(world.status, status, "{:?}", world.body);
}

#[then(
    regex = r#"^the service "([^"]+)" has tag "([^"]+)" with value "([^"]+)" and purl "([^"]+)"$"#
)]
fn service_has(world: &mut Scenario, service: String, key: String, value: String, purl: String) {
    assert_eq!(world.body["name"], service.as_str());
    assert_eq!(world.body["tags"][key.as_str()], value.as_str());
    assert_eq!(world.body["purl"], purl.as_str());
}

#[then(regex = r"^I see the services (.+)$")]
fn sees_services(world: &mut Scenario, list: String) {
    assert_eq!(world.status, 200, "{:?}", world.body);
    let names: Vec<String> = world.body["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|s| s["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(names, quoted(&list));
}

#[then(regex = r#"^("[^"]+" is (?:optional|mandatory).*)$"#)]
async fn rules_are(world: &mut Scenario, text: String) {
    let service = world
        .service_ids
        .keys()
        .next()
        .cloned()
        .unwrap_or_else(|| unreachable!("no service"));
    let path = format!("/services/{}/stage-rules", world.service(&service));
    world.call("GET", &path, None, None).await;
    let by_id: HashMap<String, String> = world.body["items"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|r| {
            (
                r["stageId"].as_str().unwrap_or_default().to_owned(),
                r["requirement"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let words: Vec<&str> = text
        .split_whitespace()
        .filter(|w| {
            let w = w.trim_matches(|c| c == ',' || c == '"');
            w == "optional" || w == "mandatory"
        })
        .collect();
    for (stage, word) in quoted(&text).iter().zip(words) {
        let id = &world.stage_ids[&("shop".to_owned(), stage.clone())];
        assert_eq!(
            by_id.get(id).map(String::as_str),
            Some(word.trim_matches(|c| c == ',' || c == '"')),
            "stage {stage}"
        );
    }
}

#[tokio::main]
async fn main() {
    for feature in FEATURES {
        Scenario::cucumber()
            .fail_on_skipped()
            .run_and_exit(*feature)
            .await;
    }
}
