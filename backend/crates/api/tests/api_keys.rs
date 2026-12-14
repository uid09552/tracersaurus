//! API keys at the HTTP edge (task T4.3, REQ-KEY-001 to 008): creating, listing
//! and revoking keys, authenticating with `X-API-Key`, and what never leaks.

use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, UNIX_EPOCH},
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{Authentication, Limits, Metrics, api_key_routes, router_observed, v1};
use tracersaurus_application::{
    api_keys::{ApiKeys, KEY_OWNER_MAX_STALENESS, KeyAuthenticator, KeyOwner},
    auth::{
        AuthContext, AuthError, AuthMethod, Authenticator, ClaimSettings, Principal, UserDirectory,
    },
    ports::{AuditEvent, AuditLog, FixedClock, Readiness, TokenVerifier},
    testing::{InMemoryProjects, SequentialKeys},
};
use tracersaurus_domain::{Role, TenantId, TenantName};
use tracing_subscriber::fmt::MakeWriter;

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
type TestResult = Result<(), Box<dyn std::error::Error>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const ALICE: &str = "00000000-0000-4000-8000-0000000000a1";
const VERA: &str = "00000000-0000-4000-8000-0000000000b2";
const FUTURE: &str = "2027-06-30T00:00:00Z";

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> Fut<'_, bool> {
        Box::pin(async { true })
    }
}

/// Tokens `alice` (role user) and `vera` (role viewer), both of tenant acme.
struct Verifier;

impl TokenVerifier for Verifier {
    fn verify<'a>(&'a self, token: &'a str) -> Fut<'a, Result<Value, AuthError>> {
        Box::pin(async move {
            let role = match token {
                "alice" => "user",
                "vera" => "viewer",
                _ => return Err(AuthError::Unauthorized),
            };
            Ok(json!({
                "iss": "https://idp", "sub": token, "name": token,
                "tenant": "acme", "roles": [role],
            }))
        })
    }
}

struct Directory;

impl UserDirectory for Directory {
    fn tenant_id<'a>(&'a self, _: &'a TenantName) -> Fut<'a, Result<Option<TenantId>, AuthError>> {
        Box::pin(async { Ok(TenantId::new(ACME).ok()) })
    }

    fn record_login<'a>(
        &'a self,
        _: &'a TenantId,
        principal: &'a Principal,
    ) -> Fut<'a, Result<String, AuthError>> {
        let id = if principal.subject == "alice" {
            ALICE
        } else {
            VERA
        };
        Box::pin(async move { Ok(id.to_owned()) })
    }
}

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

fn clock() -> Arc<FixedClock> {
    // 2027-01-15T08:00:00Z.
    Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000)))
}

fn owner(user: &str, role: Role) -> KeyOwner {
    KeyOwner {
        tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: user.to_owned(),
        subject: user.to_owned(),
        display_name: user.to_owned(),
        key_id: String::new(),
        key_role: role,
        owner_role: role,
        owner_seen_at: UNIX_EPOCH + Duration::from_secs(1_800_000_000),
    }
}

fn app_over(
    authentication: impl FnOnce(Arc<Authenticator>, Arc<KeyAuthenticator>) -> Authentication,
) -> Router {
    let store = Arc::new(InMemoryProjects::default());
    store.add_key_owner(owner(ALICE, Role::User));
    store.add_key_owner(owner(VERA, Role::Viewer));
    let keys = Arc::new(ApiKeys::new(
        store.clone(),
        Arc::new(SequentialKeys::default()),
        clock(),
        Arc::new(Quiet),
    ));
    let tokens = Arc::new(Authenticator::new(
        Arc::new(Verifier),
        Arc::new(Directory),
        ClaimSettings::default(),
    ));
    let authenticator = Arc::new(KeyAuthenticator::new(
        store,
        clock(),
        KEY_OWNER_MAX_STALENESS,
    ));
    router_observed(
        Limits {
            rate_limit_per_minute: 100_000,
            ..Limits::default()
        },
        Arc::new(Ready),
        v1(authentication(tokens, authenticator), api_key_routes(keys)),
        Arc::new(Metrics::new()),
    )
}

fn app() -> Router {
    app_over(Authentication::with_keys)
}

type Sent = (StatusCode, Value, Option<String>);

async fn send(
    app: &Router,
    headers: &[(&str, &str)],
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<Sent, Box<dyn std::error::Error>> {
    let mut request = Request::builder()
        .method(method)
        .uri(format!("/api/v1{path}"));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if body.is_some() {
        request = request.header("content-type", "application/json");
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::from(body.unwrap_or_default().to_owned()))?)
        .await?;
    let status = response.status();
    let cache = response
        .headers()
        .get("cache-control")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = response.into_body().collect().await?.to_bytes();
    let json = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    Ok((status, json, cache))
}

fn bearer(token: &str) -> [(&'static str, String); 1] {
    [("authorization", format!("Bearer {token}"))]
}

async fn as_token(
    app: &Router,
    token: &str,
    method: &str,
    path: &str,
    body: Option<&str>,
) -> Result<Sent, Box<dyn std::error::Error>> {
    let [(name, value)] = bearer(token);
    send(app, &[(name, &value)], method, path, body).await
}

fn new_key(role: Option<&str>) -> String {
    match role {
        Some(role) => json!({"name": "ci", "role": role, "expiresAt": FUTURE}).to_string(),
        None => json!({"name": "ci", "expiresAt": FUTURE}).to_string(),
    }
}

/// Creates a key as alice and returns (id, full key).
async fn created(app: &Router) -> Result<(String, String), Box<dyn std::error::Error>> {
    let (status, body, _) =
        as_token(app, "alice", "POST", "/me/api-keys", Some(&new_key(None))).await?;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    Ok((
        body["apiKey"]["id"].as_str().ok_or("no id")?.to_owned(),
        body["secret"].as_str().ok_or("no secret")?.to_owned(),
    ))
}

#[tokio::test]
async fn the_secret_is_in_the_creating_response_only_and_never_cached() -> TestResult {
    let app = app();
    let (status, body, cache) =
        as_token(&app, "alice", "POST", "/me/api-keys", Some(&new_key(None))).await?;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(cache.as_deref(), Some("no-store"));
    let secret = body["secret"].as_str().ok_or("no secret")?;
    assert!(secret.starts_with("trsk_"), "{secret}");
    assert_eq!(body["apiKey"]["role"], "user");
    assert_eq!(body["apiKey"]["createdBy"]["kind"], "user");
    assert!(body["apiKey"].get("secret").is_none(), "{body}");

    let (status, list, _) = as_token(&app, "alice", "GET", "/me/api-keys", None).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["items"].as_array().map(Vec::len), Some(1));
    assert!(
        !list.to_string().contains(secret),
        "the list shows the secret: {list}"
    );
    Ok(())
}

#[tokio::test]
async fn a_key_authenticates_with_x_api_key_and_acts_as_its_owner() -> TestResult {
    let app = app();
    let (_, key) = created(&app).await?;
    let (status, me, _) = send(&app, &[("x-api-key", &key)], "GET", "/me", None).await?;
    assert_eq!(status, StatusCode::OK, "{me}");
    assert_eq!(me["authMethod"], "apiKey");
    assert_eq!(me["roles"], json!(["user"]));
    assert_eq!(me["devMode"], false);
    Ok(())
}

#[tokio::test]
async fn a_key_cannot_manage_keys() -> TestResult {
    let app = app();
    let (_, key) = created(&app).await?;
    for (method, path, body) in [
        ("GET", "/me/api-keys".to_owned(), None),
        ("POST", "/me/api-keys".to_owned(), Some(new_key(None))),
        ("DELETE", "/me/api-keys/aaaaaaaaaaaa".to_owned(), None),
    ] {
        let (status, _, _) =
            send(&app, &[("x-api-key", &key)], method, &path, body.as_deref()).await?;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {path}");
    }
    Ok(())
}

#[tokio::test]
async fn every_key_failure_is_the_same_401() -> TestResult {
    let app = app();
    let (id, key) = created(&app).await?;
    let (status, _, _) =
        as_token(&app, "alice", "DELETE", &format!("/me/api-keys/{id}"), None).await?;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let wrong_secret = format!("trsk_{id}_{}", "A".repeat(52));
    let mut answers = Vec::new();
    for presented in [
        key.as_str(),
        wrong_secret.as_str(),
        "trsk_zzzzzzzzzzzz_AAAA",
        "not a key",
        "",
    ] {
        let (status, body, _) = send(&app, &[("x-api-key", presented)], "GET", "/me", None).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{presented:?}");
        let mut body = body;
        body.as_object_mut().map(|o| o.remove("traceId"));
        answers.push(body);
    }
    assert!(
        answers.windows(2).all(|pair| pair[0] == pair[1]),
        "{answers:?}"
    );
    Ok(())
}

#[tokio::test]
async fn both_headers_are_a_bad_request_and_a_bearer_token_is_not_a_key() -> TestResult {
    let app = app();
    let (_, key) = created(&app).await?;
    let (status, _, _) = send(
        &app,
        &[("x-api-key", &key), ("authorization", "Bearer alice")],
        "GET",
        "/me",
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _, _) = send(
        &app,
        &[("authorization", &format!("Bearer {key}"))],
        "GET",
        "/me",
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn an_api_key_is_not_accepted_where_keys_are_not_wired() -> TestResult {
    let app = app_over(|tokens, _| Authentication::Tokens(tokens));
    let (status, _, _) = send(
        &app,
        &[(
            "x-api-key",
            &format!("trsk_aaaaaaaaaaaa_{}", "A".repeat(52)),
        )],
        "GET",
        "/me",
        None,
    )
    .await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn a_viewer_cannot_make_a_stronger_key_and_input_is_validated() -> TestResult {
    let app = app();
    let (status, _, _) = as_token(
        &app,
        "vera",
        "POST",
        "/me/api-keys",
        Some(&new_key(Some("user"))),
    )
    .await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body, _) =
        as_token(&app, "vera", "POST", "/me/api-keys", Some(&new_key(None))).await?;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["apiKey"]["role"], "viewer");

    for (body, pointer) in [
        (json!({"name": "", "expiresAt": FUTURE}), "/name"),
        (
            json!({"name": "ci", "expiresAt": "2020-01-01T00:00:00Z"}),
            "/expiresAt",
        ),
        (
            json!({"name": "ci", "expiresAt": "2099-01-01T00:00:00Z"}),
            "/expiresAt",
        ),
        (
            json!({"name": "ci", "role": "admin", "expiresAt": FUTURE}),
            "/role",
        ),
    ] {
        let (status, problem, _) = as_token(
            &app,
            "alice",
            "POST",
            "/me/api-keys",
            Some(&body.to_string()),
        )
        .await?;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert!(
            problem.to_string().contains(pointer),
            "{pointer}: {problem}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn revoking_stops_the_key_is_idempotent_and_others_keys_are_unknown() -> TestResult {
    let app = app();
    let (id, key) = created(&app).await?;
    let path = format!("/me/api-keys/{id}");
    let (status, _, _) = as_token(&app, "vera", "DELETE", &path, None).await?;
    assert_eq!(status, StatusCode::NOT_FOUND);
    for _ in 0..2 {
        let (status, _, _) = as_token(&app, "alice", "DELETE", &path, None).await?;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (status, _, _) = send(&app, &[("x-api-key", &key)], "GET", "/me", None).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    Ok(())
}

#[tokio::test]
async fn repeated_failures_from_one_source_are_limited() -> TestResult {
    let app = app();
    let (id, _) = created(&app).await?;
    let wrong = format!("trsk_{id}_{}", "B".repeat(52));
    for _ in 0..10 {
        let (status, _, _) = send(&app, &[("x-api-key", &wrong)], "GET", "/me", None).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
    }
    let (status, _, _) = send(&app, &[("x-api-key", &wrong)], "GET", "/me", None).await?;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    // Other credentials of the same source are not locked out by one key's failures.
    let (status, _, _) = as_token(&app, "alice", "GET", "/me/api-keys", None).await?;
    assert_eq!(status, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn dev_mode_may_manage_keys() -> TestResult {
    let app = app_over(|_, _| {
        Authentication::Dev(Box::new(AuthContext {
            method: AuthMethod::Dev,
            tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
            tenant: TenantName::dev(),
            user_id: ALICE.to_owned(),
            subject: "dev".to_owned(),
            display_name: "Dev".to_owned(),
            role: Role::User,
            api_key_id: None,
        }))
    });
    let (status, body, _) = send(&app, &[], "POST", "/me/api-keys", Some(&new_key(None))).await?;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    Ok(())
}

// ---- logs ----

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

struct Writer(Captured);

impl io::Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Ok(mut bytes) = (self.0).0.lock() {
            bytes.extend_from_slice(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Captured {
    type Writer = Writer;

    fn make_writer(&'a self) -> Writer {
        Writer(self.clone())
    }
}

fn captured() -> &'static Captured {
    static CAPTURED: OnceLock<Captured> = OnceLock::new();
    CAPTURED.get_or_init(|| {
        let captured = Captured::default();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(captured.clone())
            .finish();
        let _ = tracing::subscriber::set_global_default(subscriber);
        captured
    })
}

#[tokio::test]
async fn the_secret_never_reaches_the_logs() -> TestResult {
    let log = captured();
    let app = app();
    let (_, key) = created(&app).await?;
    let (_, _, _) = send(
        &app,
        &[("x-api-key", &key), ("x-request-id", "key-log-1")],
        "GET",
        "/me",
        None,
    )
    .await?;
    let wrong = format!("{}X", &key[..key.len() - 1]);
    let (_, _, _) = send(
        &app,
        &[("x-api-key", &wrong), ("x-request-id", "key-log-2")],
        "GET",
        "/me",
        None,
    )
    .await?;
    let text = {
        let bytes = log.0.lock().map(|b| b.clone()).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let secret = key.rsplit('_').next().ok_or("no secret part")?;
    let wrong_secret = wrong.rsplit('_').next().ok_or("no secret part")?;
    assert!(
        text.contains("key-log-1"),
        "the request was not logged: {text}"
    );
    assert!(!text.contains(secret), "the secret is in the log");
    assert!(
        !text.contains(wrong_secret),
        "a presented secret is in the log"
    );
    Ok(())
}
