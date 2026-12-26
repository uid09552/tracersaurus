//! Webhooks at the HTTP and MCP edge (REQ-WHK-001 to 003 and 008): roles,
//! session-only changes, other tenants, and that no answer holds an address or,
//! after creation, a secret.

use std::{
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use axum::{
    Router,
    body::Body,
    http::{HeaderMap, Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, api_key_routes, project_routes, router_observed, v1_with_mcp,
    webhook_routes,
};
use tracersaurus_application::{
    api_keys::{ApiKeys, KEY_OWNER_MAX_STALENESS, KeyAuthenticator, KeyOwner},
    auth::{AuthError, Authenticator, ClaimSettings, Principal, UserDirectory},
    ports::{AuditEvent, AuditLog, FixedClock, Readiness, TokenVerifier},
    projects::Projects,
    testing::{InMemoryProjects, SequentialKeys},
    webhooks::{SigningSecret, SigningSecrets, Webhooks},
};
use tracersaurus_domain::{Role, TenantId, TenantName, WebhookPolicy};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type TestResult = Result<(), Box<dyn std::error::Error>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const GLOBEX: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";
const URL: &str = "https://hooks.example.com/t/top-secret";

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> Fut<'_, bool> {
        Box::pin(async { true })
    }
}

/// `alice` (user) and `vera` (viewer) of acme, `gus` (user) of globex.
struct Verifier;

impl TokenVerifier for Verifier {
    fn verify<'a>(&'a self, token: &'a str) -> Fut<'a, Result<Value, AuthError>> {
        Box::pin(async move {
            let (tenant, role) = match token {
                "alice" => ("acme", "user"),
                "vera" => ("acme", "viewer"),
                "gus" => ("globex", "user"),
                _ => return Err(AuthError::Unauthorized),
            };
            Ok(json!({
                "iss": "https://idp", "sub": token, "name": token,
                "tenant": tenant, "roles": [role],
            }))
        })
    }
}

struct Directory;

impl UserDirectory for Directory {
    fn tenant_id<'a>(
        &'a self,
        name: &'a TenantName,
    ) -> Fut<'a, Result<Option<TenantId>, AuthError>> {
        let id = if name.as_str() == "acme" {
            ACME
        } else {
            GLOBEX
        };
        Box::pin(async move { Ok(TenantId::new(id).ok()) })
    }

    fn record_login<'a>(
        &'a self,
        _: &'a TenantId,
        principal: &'a Principal,
    ) -> Fut<'a, Result<String, AuthError>> {
        Box::pin(async move { Ok(format!("user-{}", principal.subject)) })
    }
}

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

struct Secrets;

impl SigningSecrets for Secrets {
    fn secret(&self, _: &TenantId, webhook_id: &str) -> Option<SigningSecret> {
        Some(SigningSecret::new(format!("whsec_{webhook_id}")))
    }
}

fn app(allowed: &[&str]) -> Router {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)));
    store.add_key_owner(KeyOwner {
        tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user-alice".to_owned(),
        subject: "alice".to_owned(),
        display_name: "alice".to_owned(),
        key_id: String::new(),
        key_role: Role::User,
        owner_role: Role::User,
        owner_seen_at: UNIX_EPOCH + Duration::from_secs(1_800_000_000),
    });
    let allowed: Vec<String> = allowed.iter().map(|h| (*h).to_owned()).collect();
    let policy = WebhookPolicy::new(&allowed, &[]).unwrap_or_else(|e| unreachable!("{e}"));
    let routes = project_routes(Arc::new(Projects::new(
        store.clone(),
        clock.clone(),
        Arc::new(Quiet),
    )))
    .merge(api_key_routes(Arc::new(ApiKeys::new(
        store.clone(),
        Arc::new(SequentialKeys::default()),
        clock.clone(),
        Arc::new(Quiet),
    ))))
    .merge(webhook_routes(Arc::new(Webhooks::new(
        store.clone(),
        Arc::new(policy),
        Arc::new(Secrets),
        clock.clone(),
        Arc::new(Quiet),
    ))));
    let tokens = Arc::new(Authenticator::new(
        Arc::new(Verifier),
        Arc::new(Directory),
        ClaimSettings::default(),
    ));
    let keys = Arc::new(KeyAuthenticator::new(store, clock, KEY_OWNER_MAX_STALENESS));
    router_observed(
        Limits {
            rate_limit_per_minute: 100_000,
            ..Limits::default()
        },
        Arc::new(Ready),
        v1_with_mcp(Authentication::with_keys(tokens, keys), routes),
        Arc::new(Metrics::new()),
    )
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

async fn send(
    app: &Router,
    caller: &str,
    method: &str,
    uri: &str,
    if_match: Option<&str>,
    body: Option<Value>,
) -> Result<Answer, Box<dyn std::error::Error>> {
    let mut request = Request::builder().method(method).uri(uri);
    request = if caller.starts_with("trsk_") {
        request.header("x-api-key", caller)
    } else {
        request.header("authorization", format!("Bearer {caller}"))
    };
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    if let Some(tag) = if_match {
        request = request.header("if-match", tag);
    }
    let payload = body.map(|b| b.to_string()).unwrap_or_default();
    let response = app
        .clone()
        .oneshot(request.body(Body::from(payload))?)
        .await?;
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await?.to_bytes();
    Ok(Answer {
        status: parts.status,
        headers: parts.headers,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    })
}

async fn tool(
    app: &Router,
    caller: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, Box<dyn std::error::Error>> {
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": name, "arguments": arguments}});
    Ok(send(app, caller, "POST", "/mcp", None, Some(message))
        .await?
        .body)
}

/// acme's project and webhook.
async fn seeded(app: &Router) -> Result<(String, String), Box<dyn std::error::Error>> {
    let project = send(
        app,
        "alice",
        "POST",
        "/api/v1/projects",
        None,
        Some(json!({"name": "shop"})),
    )
    .await?;
    let project = project.body["id"].as_str().ok_or("project")?.to_owned();
    let made = send(app, "alice", "POST", &hooks(&project), None, Some(input())).await?;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let id = made.body["webhook"]["id"].as_str().ok_or("id")?.to_owned();
    Ok((project, id))
}

fn hooks(project: &str) -> String {
    format!("/api/v1/projects/{project}/webhooks")
}

fn hook(id: &str) -> String {
    format!("/api/v1/webhooks/{id}")
}

fn input() -> Value {
    json!({"name": "relay", "url": URL, "events": ["release.recorded"]})
}

#[tokio::test]
async fn req_whk_002_the_answers_carry_no_address_and_the_secret_once() -> TestResult {
    let app = app(&["hooks.example.com"]);
    let project = send(
        &app,
        "alice",
        "POST",
        "/api/v1/projects",
        None,
        Some(json!({"name": "shop"})),
    )
    .await?;
    let project = project.body["id"].as_str().ok_or("project")?.to_owned();
    let made = send(&app, "alice", "POST", &hooks(&project), None, Some(input())).await?;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.body);
    let id = made.body["webhook"]["id"].as_str().ok_or("id")?.to_owned();
    assert_eq!(
        made.headers.get("location").and_then(|v| v.to_str().ok()),
        Some(hook(&id).as_str())
    );
    assert!(made.headers.get("etag").is_some());
    assert_eq!(
        made.headers
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-store")
    );
    assert_eq!(made.body["secret"], format!("whsec_{id}"));
    assert_eq!(made.body["webhook"]["host"], "hooks.example.com");
    assert_eq!(made.body["webhook"]["active"], true);
    assert!(!made.body.to_string().contains("top-secret"));

    let read = send(&app, "vera", "GET", &hook(&id), None, None).await?;
    let listed = send(&app, "vera", "GET", &hooks(&project), None, None).await?;
    let changed = send(
        &app,
        "alice",
        "PATCH",
        &hook(&id),
        made.headers.get("etag").and_then(|v| v.to_str().ok()),
        Some(json!({"url": "https://hooks.example.com/t/other-secret"})),
    )
    .await?;
    for answer in [&read, &listed, &changed] {
        assert_eq!(answer.status, StatusCode::OK, "{}", answer.body);
        let text = answer.body.to_string();
        for secret in ["top-secret", "other-secret", "whsec_"] {
            assert!(!text.contains(secret), "{text}");
        }
    }
    assert_eq!(listed.body["items"][0]["name"], "relay");
    let sent = send(
        &app,
        "vera",
        "GET",
        &format!("{}/deliveries", hook(&id)),
        None,
        None,
    )
    .await?;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.body);
    assert_eq!(sent.body, json!({"items": []}));
    Ok(())
}

#[tokio::test]
async fn req_whk_001_viewers_and_api_keys_change_nothing() -> TestResult {
    let app = app(&["hooks.example.com"]);
    let (project, id) = seeded(&app).await?;
    let key = send(
        &app,
        "alice",
        "POST",
        "/api/v1/me/api-keys",
        None,
        Some(json!({"name": "ci", "expiresAt": "2027-06-30T00:00:00Z"})),
    )
    .await?;
    let key = key.body["secret"].as_str().ok_or("key")?.to_owned();
    for caller in ["vera", key.as_str()] {
        for (method, uri, body) in [
            ("POST", hooks(&project), Some(input())),
            ("PATCH", hook(&id), Some(json!({"active": false}))),
            ("DELETE", hook(&id), None),
        ] {
            let answer = send(&app, caller, method, &uri, Some("\"1\""), body).await?;
            assert_eq!(answer.status, StatusCode::FORBIDDEN, "{method} {uri}");
        }
    }
    // A key reads with its role.
    for uri in [
        hooks(&project),
        hook(&id),
        format!("{}/deliveries", hook(&id)),
    ] {
        let answer = send(&app, &key, "GET", &uri, None, None).await?;
        assert_eq!(answer.status, StatusCode::OK, "{uri}");
    }
    let still = send(&app, "vera", "GET", &hook(&id), None, None).await?;
    assert_eq!(still.body["active"], true);
    Ok(())
}

#[tokio::test]
async fn req_whk_001_no_operation_or_tool_reaches_another_tenants_webhook() -> TestResult {
    let app = app(&["hooks.example.com"]);
    let (project, id) = seeded(&app).await?;
    for (method, uri, body) in [
        ("GET", hooks(&project), None),
        ("POST", hooks(&project), Some(input())),
        ("GET", hook(&id), None),
        ("PATCH", hook(&id), Some(json!({"active": false}))),
        ("DELETE", hook(&id), None),
        ("GET", format!("{}/deliveries", hook(&id)), None),
    ] {
        let answer = send(&app, "gus", method, &uri, Some("\"1\""), body).await?;
        assert_eq!(answer.status, StatusCode::NOT_FOUND, "{method} {uri}");
    }
    for (name, arguments) in [
        ("list_webhooks", json!({"projectId": project})),
        ("list_webhook_deliveries", json!({"webhookId": id})),
    ] {
        let theirs = tool(&app, "gus", name, arguments.clone()).await?;
        assert_eq!(
            theirs["result"]["structuredContent"]["status"], 404,
            "{name}: {theirs}"
        );
        for mine in ["alice", "vera"] {
            let answer = tool(&app, mine, name, arguments.clone()).await?;
            assert_eq!(
                answer["result"]["structuredContent"]["status"], 200,
                "{name}: {answer}"
            );
            assert!(!answer.to_string().contains("top-secret"), "{answer}");
        }
    }
    let still = send(&app, "vera", "GET", &hook(&id), None, None).await?;
    assert_eq!(still.body["active"], true);
    Ok(())
}

#[tokio::test]
async fn req_whk_001_mcp_offers_reading_only() -> TestResult {
    let app = app(&["hooks.example.com"]);
    let message = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
    let listed = send(&app, "alice", "POST", "/mcp", None, Some(message)).await?;
    let mut names: Vec<&str> = listed.body["result"]["tools"]
        .as_array()
        .ok_or("tools")?
        .iter()
        .filter_map(|t| t["name"].as_str())
        .filter(|n| n.contains("webhook"))
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["list_webhook_deliveries", "list_webhooks"]);
    Ok(())
}

#[tokio::test]
async fn req_whk_003_problems_name_the_field_and_repeat_no_address() -> TestResult {
    let on = app(&["hooks.example.com"]);
    let (project, id) = seeded(&on).await?;
    let bad = json!({"name": "two", "url": "https://other.example.net/top-secret", "events": ["release.recorded"]});
    let answer = send(&on, "alice", "POST", &hooks(&project), None, Some(bad)).await?;
    assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(answer.body["errors"][0]["pointer"], "/url");
    let text = answer.body.to_string();
    assert!(!text.contains("top-secret"), "{text}");
    assert!(!text.contains("hooks.example.com"), "{text}");
    for (field, value) in [("events", json!(URL)), ("active", json!(URL))] {
        let mut wrong = input();
        wrong[field] = value;
        let answer = send(&on, "alice", "POST", &hooks(&project), None, Some(wrong)).await?;
        assert_eq!(answer.status, StatusCode::UNPROCESSABLE_ENTITY, "{field}");
        let text = answer.body.to_string();
        assert!(!text.contains("top-secret"), "{text}");
    }
    let again = send(&on, "alice", "POST", &hooks(&project), None, Some(input())).await?;
    assert_eq!(again.status, StatusCode::CONFLICT);
    let no_tag = send(
        &on,
        "alice",
        "PATCH",
        &hook(&id),
        None,
        Some(json!({"active": false})),
    )
    .await?;
    assert_eq!(no_tag.status, StatusCode::PRECONDITION_REQUIRED);
    for query in ["sort=-name", "nope=1", "cursor=x"] {
        let uri = format!("{}?{query}", hooks(&project));
        let answer = send(&on, "alice", "GET", &uri, None, None).await?;
        assert_eq!(answer.status, StatusCode::BAD_REQUEST, "{query}");
    }
    let gone = send(&on, "alice", "DELETE", &hook(&id), None, None).await?;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    Ok(())
}
