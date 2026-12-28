//! Runs the Given/When/Then scenarios in `docs/requirements/features/` against the REST router
//! with in-memory stores (ADR 0014). Only the features listed in `FEATURES` have steps yet;
//! a step without an implementation fails the run, so a listed feature is never half-covered.

use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, Mutex, PoisonError},
    time::SystemTime,
};

use axum::{Router, body::Body, http::Request};
use cucumber::{World, given, then, when};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, TrainApi, dependents_routes, project_routes,
    release_overview_routes, release_routes, router_observed, schedule_routes, service_routes,
    stage_event_routes, stage_routes, stage_rule_routes, staging_routes, train_routes, v1_with_mcp,
    version_routes, webhook_routes,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependents::Dependents,
    ports::{AuditEvent, AuditLog, Clock, Readiness},
    projects::Projects,
    release_overview::ReleaseOverview,
    releases::Releases,
    schedule::Schedule,
    services::Services,
    stage_events::StageEvents,
    stage_rules::StageRules,
    stages::Stages,
    staging_board::StagingBoard,
    testing::InMemoryProjects,
    trains::Trains,
    versions::Versions,
};
use tracersaurus_domain::{Role, TenantId, TenantName};

#[path = "bdd/as_of.rs"]
mod as_of;
#[path = "bdd/release_overview.rs"]
mod release_overview;
#[path = "bdd/releases.rs"]
mod releases;
#[path = "bdd/rollback.rs"]
mod rollback;
#[path = "bdd/webhooks.rs"]
mod webhooks;

const FEATURES: &[&str] = &[
    "../../../docs/requirements/features/services.feature",
    "../../../docs/requirements/features/projects.feature",
    // stages.feature has steps but is not listed: REQ-STAGE-001 expects positions
    // 1, 2, 3 and the API contract starts at 0. A person decides which is right.
    "../../../docs/requirements/features/versions.feature",
    "../../../docs/requirements/features/rollback.feature",
    "../../../docs/requirements/features/as-of-board.feature",
    // webhooks-delivery.feature is run by the named tests of the worker.
    "../../../docs/requirements/features/webhooks.feature",
    "../../../docs/requirements/features/releases.feature",
];
const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const GLOBEX: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}

/// The server time of a scenario; a step can set it.
struct ScenarioClock(Mutex<SystemTime>);

impl ScenarioClock {
    fn set(&self, now: SystemTime) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = now;
    }
}

impl Clock for ScenarioClock {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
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
    versions: Arc<Versions>,
    events: Arc<StageEvents>,
    trains: Arc<Trains>,
    releases: Arc<Releases>,
    schedule: Arc<Schedule>,
    board: Arc<StagingBoard>,
    dependents: Arc<Dependents>,
    overview: Arc<ReleaseOverview>,
    /// Service-version ID to project name.
    version_projects: HashMap<String, String>,
    /// The cursor, the names seen and the whole MCP answer of the releases steps.
    cursor: String,
    seen: Vec<String>,
    raw: String,
    /// What `dependents` answers from.
    contents: Arc<rollback::Contents>,
    clock: Arc<ScenarioClock>,
    store: Arc<InMemoryProjects>,
    /// The hosts the operator allows for webhooks.
    webhook_hosts: Vec<String>,
    /// The caller sends an API key.
    api_key: bool,
    /// The webhook of the scenario.
    webhook_id: String,
    /// The history before the step that is checked against it.
    history_before: Vec<Value>,
    /// (project name, what) to the path that reads it back.
    records: Vec<(String, String)>,
    role: Role,
    tenant: &'static str,
    /// The project the last scenario step created or read.
    last_project: String,
    /// Project name to ID.
    project_ids: HashMap<String, String>,
    /// (project name, stage name) to stage ID.
    stage_ids: HashMap<(String, String), String>,
    /// Service name to (project name, service ID); a scenario never reuses a name across projects.
    service_ids: HashMap<String, String>,
    /// "service version" to service-version ID.
    version_ids: HashMap<String, String>,
    /// The statuses of a step that sends several requests.
    statuses: Vec<u16>,
    /// The ID a stage had before it was renamed.
    renamed_stage: String,
    /// Makes every recorded stage event its own request.
    requests: u32,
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
        let clock = Arc::new(ScenarioClock(Mutex::new(
            SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_803_859_200),
        )));
        let events = Arc::new(StageEvents::new(
            store.clone(),
            clock.clone(),
            Arc::new(Quiet),
        ));
        let contents = Arc::new(rollback::Contents::default());
        Self {
            store: store.clone(),
            webhook_hosts: Vec::new(),
            api_key: false,
            webhook_id: String::new(),
            projects: Arc::new(Projects::new(store.clone(), clock.clone(), Arc::new(Quiet))),
            services: Arc::new(Services::new(store.clone(), clock.clone(), Arc::new(Quiet))),
            stages: Arc::new(Stages::new(store.clone(), clock.clone(), Arc::new(Quiet))),
            rules: Arc::new(StageRules::new(store.clone(), Arc::new(Quiet))),
            versions: Arc::new(Versions::new(store.clone(), clock.clone(), Arc::new(Quiet))),
            schedule: Arc::new(Schedule::new(store.clone(), clock.clone())),
            board: Arc::new(StagingBoard::new(store.clone(), store.clone())),
            dependents: Arc::new(Dependents::new(contents.clone(), events.clone())),
            contents,
            overview: Arc::new(ReleaseOverview::new(store.clone(), clock.clone())),
            version_projects: HashMap::new(),
            cursor: String::new(),
            seen: Vec::new(),
            raw: String::new(),
            clock: clock.clone(),
            history_before: Vec::new(),
            events,
            releases: Arc::new(Releases::new(store.clone(), clock.clone(), Arc::new(Quiet))),
            trains: Arc::new(Trains::new(store.clone(), store, clock, Arc::new(Quiet))),
            records: Vec::new(),
            role: Role::User,
            tenant: "acme",
            last_project: String::new(),
            project_ids: HashMap::new(),
            stage_ids: HashMap::new(),
            service_ids: HashMap::new(),
            version_ids: HashMap::new(),
            statuses: Vec::new(),
            renamed_stage: String::new(),
            requests: 0,
            status: 0,
            body: Value::Null,
        }
    }

    fn app(&self) -> Router {
        let context = AuthContext {
            method: if self.api_key {
                AuthMethod::ApiKey
            } else {
                AuthMethod::Dev
            },
            tenant_id: TenantId::new(if self.tenant == "globex" {
                GLOBEX
            } else {
                ACME
            })
            .unwrap_or_else(|e| unreachable!("{e}")),
            tenant: TenantName::new(self.tenant).unwrap_or_else(|e| unreachable!("{e}")),
            user_id: "user-1".to_owned(),
            subject: "sub".to_owned(),
            display_name: "Release Manager".to_owned(),
            role: self.role,
            api_key_id: None,
        };
        router_observed(
            Limits::default(),
            Arc::new(Ready),
            v1_with_mcp(
                Authentication::Dev(Box::new(context)),
                project_routes(self.projects.clone())
                    .merge(service_routes(self.services.clone()))
                    .merge(stage_routes(self.stages.clone()))
                    .merge(stage_rule_routes(self.rules.clone()))
                    .merge(version_routes(self.versions.clone(), self.events.clone()))
                    .merge(stage_event_routes(self.events.clone()))
                    .merge(release_routes(self.releases.clone(), self.events.clone()))
                    .merge(schedule_routes(self.schedule.clone()))
                    .merge(release_overview_routes(self.overview.clone()))
                    .merge(staging_routes(self.board.clone()))
                    .merge(dependents_routes(self.dependents.clone()))
                    .merge(webhook_routes(webhooks::use_cases(self)))
                    .merge(train_routes(TrainApi {
                        trains: self.trains.clone(),
                        versions: self.versions.clone(),
                        events: self.events.clone(),
                    })),
            ),
            Arc::new(Metrics::new()),
        )
    }

    /// Sends one MCP message and returns the JSON-RPC answer.
    async fn post_mcp(&mut self, message: Value) -> Value {
        let request = Request::builder()
            .method("POST")
            .uri("/mcp")
            .header("content-type", "application/json")
            .body(Body::from(message.to_string()))
            .unwrap_or_else(|e| unreachable!("{e}"));
        let response = self
            .app()
            .oneshot(request)
            .await
            .unwrap_or_else(|e| unreachable!("{e}"));
        let bytes = response
            .into_body()
            .collect()
            .await
            .unwrap_or_else(|e| unreachable!("{e}"))
            .to_bytes();
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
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
        if path.ends_with("/stage-events") {
            self.requests += 1;
            request = request.header("idempotency-key", format!("bdd-request-{}", self.requests));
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

#[given(regex = r#"^I am a "(user|viewer)" of tenant "(acme|globex)"$"#)]
fn set_role(world: &mut Scenario, role: String, tenant: String) {
    world.tenant = if tenant == "globex" { "globex" } else { "acme" };
    world.role = if role == "user" {
        Role::User
    } else {
        Role::Viewer
    };
}

#[given(regex = r#"^the project "([^"]+)" has stages (.+)$"#)]
async fn project_with_stages(world: &mut Scenario, name: String, stages: String) {
    let (stages, record) = match stages.split_once(" with ") {
        Some((list, rest)) => (list.to_owned(), quoted(rest).pop()),
        None => (stages, None),
    };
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
    if let Some(stage) = record {
        let stage = &world.stage_ids[&(name.clone(), stage)];
        let path = format!("/projects/{id}/stages/{stage}");
        let change = json!({ "releaseOfRecord": true });
        world.call("PATCH", &path, None, Some(change)).await;
        assert_eq!(world.status, 200, "{:?}", world.body);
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

// ---- projects.feature ----

#[given(regex = r#"^the tenants "acme" and "globex" exist$"#)]
fn tenants_exist(_world: &mut Scenario) {}

impl Scenario {
    async fn create_project(&mut self, name: &str, extra: Value) {
        let mut body = json!({ "name": name });
        if let (Some(map), Some(more)) = (body.as_object_mut(), extra.as_object()) {
            map.extend(more.clone());
        }
        self.call("POST", "/projects", None, Some(body)).await;
        if self.status == 201 {
            let id = self.body["id"].as_str().unwrap_or_default().to_owned();
            self.last_project.clone_from(&id);
            self.project_ids.insert(name.to_owned(), id);
        }
    }

    async fn stages_of(&mut self, project: &str) -> Vec<Value> {
        let path = format!("/projects/{}/stages", self.project(project));
        self.call("GET", &path, None, None).await;
        self.body["items"].as_array().cloned().unwrap_or_default()
    }

    fn names(&self) -> Vec<String> {
        self.body["items"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|i| i["name"].as_str().unwrap_or_default().to_owned())
            .collect()
    }
}

#[given(regex = r#"^the project "([^"]+)" exists(?: in tenant "acme")?$"#)]
async fn project_exists(world: &mut Scenario, name: String) {
    world.create_project(&name, json!({})).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
}

#[given(regex = r#"^the project "([^"]+)" exists with service "([^"]+)" version "([^"]+)"$"#)]
async fn project_with_version(
    world: &mut Scenario,
    name: String,
    service: String,
    version: String,
) {
    world.create_project(&name, json!({})).await;
    world.register(&name, &service, json!({})).await;
    let path = format!("/services/{}/versions/{version}", world.service(&service));
    world.call("PUT", &path, None, Some(json!({}))).await;
    assert_eq!(world.status, 201, "{:?}", world.body);
    let id = world.body["id"].as_str().unwrap_or_default().to_owned();
    world.version_ids.insert(format!("{service} {version}"), id);
}

#[given(regex = r"^the projects (.+ with labels? .+)$")]
async fn projects_with_labels(world: &mut Scenario, text: String) {
    let parts: Vec<&str> = text.split('"').collect();
    let mut projects: Vec<(String, Vec<String>)> = Vec::new();
    for (i, token) in parts.iter().enumerate().skip(1).step_by(2) {
        let after = parts.get(i + 1).copied().unwrap_or("");
        if after.trim_start().starts_with("with label") {
            projects.push(((*token).to_owned(), Vec::new()));
        } else if let Some(last) = projects.last_mut() {
            last.1.push((*token).to_owned());
        }
    }
    for (name, labels) in projects {
        world
            .create_project(&name, json!({ "labels": labels }))
            .await;
        assert_eq!(world.status, 201, "{:?}", world.body);
    }
}

#[given(regex = r"^(\d+) projects exist$")]
async fn many_projects(world: &mut Scenario, count: usize) {
    for i in 0..count {
        world
            .create_project(&format!("project-{i:03}"), json!({}))
            .await;
        assert_eq!(world.status, 201, "{:?}", world.body);
    }
}

#[when(regex = r#"^I create a project "([^"]+)" with labels (.+)$"#)]
async fn create_with_labels(world: &mut Scenario, name: String, labels: String) {
    world
        .create_project(&name, json!({ "labels": quoted(&labels) }))
        .await;
}

#[when(regex = r#"^I create a project "([^"]+)" with stages (.+)$"#)]
async fn create_with_stages(world: &mut Scenario, name: String, stages: String) {
    world
        .create_project(&name, json!({ "stages": quoted(&stages) }))
        .await;
}

#[when(regex = r#"^I create a project "([^"]+)" with the label "([^"]+)"$"#)]
async fn create_with_label(world: &mut Scenario, name: String, label: String) {
    world
        .create_project(&name, json!({ "labels": [label] }))
        .await;
}

#[when(regex = r#"^I create a project "([^"]+)" with (\d+) (labels|stages)$"#)]
async fn create_with_many(world: &mut Scenario, name: String, n: usize, field: String) {
    let items: Vec<String> = (0..n).map(|i| format!("x{i}")).collect();
    world.create_project(&name, json!({ field: items })).await;
}

#[when(regex = r#"^I create a project "([^"]+)" with an unknown field "([^"]+)"$"#)]
async fn create_with_unknown_field(world: &mut Scenario, name: String, field: String) {
    world.create_project(&name, json!({ field: "x" })).await;
}

#[when(regex = r#"^I create a project "([^"]+)"$"#)]
async fn create_plain(world: &mut Scenario, name: String) {
    world.create_project(&name, json!({})).await;
}

#[when(regex = r#"^a "(user|viewer)" of tenant "(acme|globex)" creates a project "([^"]+)"$"#)]
async fn other_tenant_creates(world: &mut Scenario, role: String, tenant: String, name: String) {
    let (before_role, before_tenant) = (world.role, world.tenant);
    set_role(world, role, tenant);
    world.create_project(&name, json!({})).await;
    world.role = before_role;
    world.tenant = before_tenant;
}

#[when(regex = r#"^I archive the project "([^"]+)"$"#)]
async fn archive_project(world: &mut Scenario, name: String) {
    let path = format!("/projects/{}", world.project(&name));
    let etag = world.call("GET", &path, None, None).await;
    world
        .call(
            "PATCH",
            &path,
            etag.as_deref(),
            Some(json!({ "archived": true })),
        )
        .await;
}

#[when(regex = r#"^I rename the project "([^"]+)" to "([^"]+)"$"#)]
async fn rename_project(world: &mut Scenario, name: String, to: String) {
    let path = format!("/projects/{}", world.project(&name));
    let etag = world.call("GET", &path, None, None).await;
    world
        .call("PATCH", &path, etag.as_deref(), Some(json!({ "name": to })))
        .await;
}

#[when(regex = r"^I list projects with (.+)$")]
async fn list_projects(world: &mut Scenario, query: String) {
    let cursor = world.body["nextCursor"].as_str().map(str::to_owned);
    let path = if let Some(limit) = query.strip_prefix("limit ") {
        format!("/projects?limit={limit}")
    } else if query == "that cursor" {
        format!("/projects?limit=50&cursor={}", cursor.unwrap_or_default())
    } else {
        let parts: Vec<&str> = query.split('"').collect();
        let mut pairs: Vec<String> = Vec::new();
        let mut key = "q";
        for (i, value) in parts.iter().enumerate().skip(1).step_by(2) {
            let word = parts[i - 1].split_whitespace().last().unwrap_or("");
            key = match word {
                "q" => "q",
                "name" => "name",
                "label" | "labels" => "label",
                _ => key,
            };
            pairs.push(format!("{key}={value}"));
        }
        format!("/projects?{}", pairs.join("&"))
    };
    world.call("GET", &path, None, None).await;
}

#[then(regex = r#"^the project "([^"]+)" has stages (.+) in that order$"#)]
async fn project_has_stages(world: &mut Scenario, project: String, stages: String) {
    let found: Vec<String> = world
        .stages_of(&project)
        .await
        .iter()
        .map(|s| s["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(found, quoted(&stages));
    world.last_project = project;
}

#[then(regex = r#"^"([^"]+)" is the release-of-record stage$"#)]
async fn is_release_of_record(world: &mut Scenario, stage: String) {
    let project = world.last_project.clone();
    let record: Vec<String> = world
        .stages_of(&project)
        .await
        .iter()
        .filter(|s| s["releaseOfRecord"] == true)
        .map(|s| s["name"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(record, [stage]);
}

#[then(regex = r#"^the problem lists the field "([^"]+)" in errors$"#)]
fn problem_lists(world: &mut Scenario, field: String) {
    let pointers: Vec<String> = world.body["errors"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter_map(|e| e["pointer"].as_str().map(str::to_owned))
        .collect();
    assert!(
        pointers
            .iter()
            .any(|p| p.trim_start_matches('/').starts_with(&field)),
        "{field} in {pointers:?}"
    );
}

#[then(regex = r#"^listing projects does not show "([^"]+)"$"#)]
async fn listing_hides(world: &mut Scenario, name: String) {
    world.call("GET", "/projects", None, None).await;
    assert!(!world.names().contains(&name), "{:?}", world.body);
}

#[then(regex = r#"^getting the project "([^"]+)" by its ID shows it as archived$"#)]
async fn shows_archived(world: &mut Scenario, name: String) {
    let path = format!("/projects/{}", world.project(&name));
    world.call("GET", &path, None, None).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
    assert_eq!(world.body["archived"], true);
}

#[then(regex = r#"^the service version "([^ "]+) ([^"]+)" can still be read$"#)]
async fn version_readable(world: &mut Scenario, service: String, version: String) {
    let path = format!(
        "/service-versions/{}",
        world.version_ids[&format!("{service} {version}")]
    );
    world.call("GET", &path, None, None).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[then(regex = r#"^the project is still named "([^"]+)"$"#)]
async fn still_named(world: &mut Scenario, name: String) {
    let path = format!("/projects/{}", world.project(&name));
    world.call("GET", &path, None, None).await;
    assert_eq!(world.body["name"], name.as_str());
}

#[then(regex = r"^I see the projects (.+) in that order$")]
fn sees_projects(world: &mut Scenario, list: String) {
    assert_eq!(world.status, 200, "{:?}", world.body);
    let expected = if list == "none" {
        Vec::new()
    } else {
        quoted(&list)
    };
    assert_eq!(world.names(), expected);
}

#[then(regex = r"^I see (\d+) projects and a nextCursor$")]
fn sees_page_with_cursor(world: &mut Scenario, count: usize) {
    assert_eq!(world.names().len(), count);
    assert!(world.body["nextCursor"].is_string());
}

#[then(regex = r"^I see the remaining (\d+) projects and no nextCursor$")]
fn sees_last_page(world: &mut Scenario, count: usize) {
    assert_eq!(world.names().len(), count);
    assert!(world.body.get("nextCursor").is_none());
}

impl Scenario {
    /// A project with a service, a released version and a release train holding it;
    /// remembers the paths that read them back.
    async fn project_with_releases(&mut self, name: &str) {
        self.create_project(name, json!({})).await;
        let service = format!("orders-of-{name}");
        self.register(name, &service, json!({})).await;
        let project = self.project(name);
        let path = format!("/services/{}/versions/1.0.0", self.service(&service));
        self.call("PUT", &path, None, Some(json!({}))).await;
        assert_eq!(self.status, 201, "{:?}", self.body);
        let version = self.body["id"].as_str().unwrap_or_default().to_owned();
        let stage = self.stages_of(name).await[0]["id"].clone();
        let events = format!("/service-versions/{version}/stage-events");
        let planned = json!({ "stageId": stage, "kind": "planned", "plannedDate": "2027-02-01" });
        self.call("POST", &events, None, Some(planned)).await;
        assert_eq!(self.status, 201, "{:?}", self.body);
        let train = format!("/projects/{project}/trains/r1");
        let dates = json!({ "startDate": "2027-02-01", "endDate": "2027-02-28" });
        self.call("PUT", &train, None, Some(dates)).await;
        assert_eq!(self.status, 201, "{:?}", self.body);
        let id = self.body["id"].as_str().unwrap_or_default().to_owned();
        let member = format!("/trains/{id}/members/{version}");
        self.call("PUT", &member, None, None).await;
        assert!(self.status < 300, "{:?}", self.body);
        for path in [
            format!("/projects/{project}"),
            format!("/services/{}", self.service(&service)),
            format!("/service-versions/{version}"),
            events,
            format!("/trains/{id}"),
        ] {
            self.records.push((name.to_owned(), path));
        }
    }

    async fn delete_project(&mut self, name: &str) {
        let path = format!("/projects/{}", self.project(name));
        let etag = self.call("GET", &path, None, None).await;
        self.call("DELETE", &path, etag.as_deref(), None).await;
    }

    /// The status of every remembered path of a project (or of the others).
    async fn read_back(&mut self, name: &str, of_that: bool) -> Vec<(String, u16)> {
        let mut statuses = Vec::new();
        for (project, path) in self.records.clone() {
            if (project == name) == of_that {
                self.call("GET", &path, None, None).await;
                statuses.push((path, self.status));
            }
        }
        assert!(!statuses.is_empty(), "nothing was recorded for {name}");
        statuses
    }
}

#[given(regex = r#"^the archived project "([^"]+)" with releases and release trains$"#)]
async fn archived_with_releases(world: &mut Scenario, name: String) {
    world.project_with_releases("other").await;
    world.project_with_releases(&name).await;
    archive_project(world, name).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[given(regex = r"^a project that is not archived, or that another project depends on$")]
async fn project_in_use(world: &mut Scenario) {
    // A dependency from another project is checked against Postgres (tests/purge.rs).
    world.project_with_releases("shop").await;
}

#[when(regex = r#"^I delete "([^"]+)" with its current ETag$"#)]
async fn delete_named(world: &mut Scenario, name: String) {
    world.delete_project(&name).await;
}

#[when(regex = r"^I delete it$")]
async fn delete_it(world: &mut Scenario) {
    world.delete_project("shop").await;
}

#[then(regex = r#"^"([^"]+)", its services, versions, stage events and release trains are gone$"#)]
async fn all_gone(world: &mut Scenario, name: String) {
    for (path, status) in world.read_back(&name, true).await {
        assert_eq!(status, 404, "{path}");
    }
}

#[then(regex = r"^other projects are unchanged$")]
async fn others_stay(world: &mut Scenario) {
    for (path, status) in world.read_back("shop", false).await {
        assert_eq!(status, 200, "{path}");
    }
}

#[then(regex = r"^nothing is removed$")]
async fn nothing_removed(world: &mut Scenario) {
    for (path, status) in world.read_back("shop", true).await {
        assert_eq!(status, 200, "{path}");
    }
}

/// Writes below the project `name`, from what `project_with_releases` made. The
/// real binary runs every write operation in `apps/service/tests/archived_project.rs`.
async fn changes_below(world: &mut Scenario, name: &str) -> Vec<u16> {
    let project = world.project(name);
    let stage = world.stages_of(name).await[0]["id"].clone();
    let service_name = format!("orders-of-{name}");
    let service = world.service(&service_name);
    let version = world.records.iter().find_map(|(owner, path)| {
        (owner == name && path.starts_with("/service-versions/") && !path.ends_with("events"))
            .then(|| path.clone())
    });
    let version = version.unwrap_or_else(|| unreachable!("no version of {name}"));
    let writes = [
        (
            "POST",
            format!("/projects/{project}/stages"),
            json!({ "name": "uat" }),
        ),
        (
            "POST",
            format!("/projects/{project}/services"),
            json!({ "name": "batch" }),
        ),
        (
            "PUT",
            format!("/services/{service}/versions/2.0.0"),
            json!({}),
        ),
        (
            "POST",
            format!("{version}/stage-events"),
            json!({ "stageId": stage, "kind": "planned", "plannedDate": "2027-03-01" }),
        ),
        (
            "PUT",
            format!("/projects/{project}/trains/r2"),
            json!({ "startDate": "2027-03-01", "endDate": "2027-03-31" }),
        ),
    ];
    let mut statuses = Vec::new();
    for (method, path, body) in writes {
        world.call(method, &path, None, Some(body)).await;
        statuses.push(world.status);
    }
    statuses
}

async fn lists_of(world: &mut Scenario, name: &str) -> Vec<Value> {
    let project = world.project(name);
    let service = world.service(&format!("orders-of-{name}"));
    let mut bodies = Vec::new();
    for path in [
        format!("/projects/{project}/stages"),
        format!("/projects/{project}/services"),
        format!("/projects/{project}/trains"),
        format!("/services/{service}/versions"),
    ] {
        world.call("GET", &path, None, None).await;
        assert_eq!(world.status, 200, "{path}");
        bodies.push(world.body.clone());
    }
    bodies
}

#[given(
    regex = r#"^the archived project "([^"]+)" with a service, a version, a stage and a release train$"#
)]
async fn archived_with_content(world: &mut Scenario, name: String) {
    world.project_with_releases(&name).await;
    archive_project(world, name).await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[when(regex = r#"^I try any change below "([^"]+)"$"#)]
async fn try_changes(world: &mut Scenario, name: String) {
    world.history_before = lists_of(world, &name).await;
    world.statuses = changes_below(world, &name).await;
    world.last_project = name;
}

#[then(regex = r#"^nothing in "([^"]+)" has changed$"#)]
async fn nothing_changed(world: &mut Scenario, name: String) {
    let now = lists_of(world, &name).await;
    assert_eq!(now, world.history_before);
}

#[when(regex = r#"^I restore "([^"]+)"$"#)]
async fn restore(world: &mut Scenario, name: String) {
    let path = format!("/projects/{}", world.project(&name));
    let etag = world.call("GET", &path, None, None).await;
    let restored = json!({ "archived": false });
    world
        .call("PATCH", &path, etag.as_deref(), Some(restored))
        .await;
    assert_eq!(world.status, 200, "{:?}", world.body);
}

#[then(regex = r"^the same changes are accepted again$")]
async fn accepted_again(world: &mut Scenario) {
    let name = world.last_project.clone();
    let statuses = changes_below(world, &name).await;
    assert!(statuses.iter().all(|s| *s < 300), "{statuses:?}");
}

#[tokio::main]
async fn main() {
    for feature in FEATURES {
        // `@ui` scenarios run in Playwright, not here.
        Scenario::cucumber()
            .fail_on_skipped()
            .filter_run_and_exit(*feature, |_, _, scenario| {
                !scenario.tags.iter().any(|t| t == "ui")
            })
            .await;
    }
}
