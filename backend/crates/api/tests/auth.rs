//! Authentication and the central role check at the HTTP edge (task T1.5,
//! REQ-AUTH-001 to 005): which status each kind of caller gets.

use std::{
    future::Future,
    io,
    pin::Pin,
    sync::{Arc, Mutex, OnceLock},
};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
    routing::MethodFilter,
};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;
use tracersaurus_api::{Authentication, Limits, Metrics, Secured, router_observed, v1};
use tracersaurus_application::{
    auth::{
        AuthContext, AuthError, AuthMethod, Authenticator, ClaimSettings, Principal, UserDirectory,
    },
    ports::{Readiness, TokenVerifier},
};
use tracersaurus_domain::{Role, TenantId, TenantName};
use tracing_subscriber::fmt::MakeWriter;

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> Fut<'_, bool> {
        Box::pin(async { true })
    }
}

/// Tokens are plain words: `user`, `viewer`, `expired`, `unknown-tenant`,
/// `outage`, `norole`, `both`.
struct Verifier;

impl TokenVerifier for Verifier {
    fn verify<'a>(&'a self, token: &'a str) -> Fut<'a, Result<Value, AuthError>> {
        Box::pin(async move {
            let (tenant, roles) = match token {
                "user" => ("acme", json!(["user"])),
                "viewer" => ("acme", json!(["viewer"])),
                "both" => ("acme", json!(["viewer", "user"])),
                "norole" => ("acme", json!(["admin"])),
                "unknown-tenant" => ("unknown-co", json!(["user"])),
                "outage" => return Err(AuthError::Unavailable),
                "diagnostic-verifier-secret" => {
                    tracing::info!(reason = "test_verifier_rejection", "JWT rejected");
                    return Err(AuthError::Unauthorized);
                }
                _ => return Err(AuthError::Unauthorized),
            };
            Ok(json!({
                "iss": "https://idp", "sub": "victor", "name": "Victor",
                "tenant": tenant, "roles": roles,
            }))
        })
    }
}

struct Directory;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";

impl UserDirectory for Directory {
    fn tenant_id<'a>(
        &'a self,
        name: &'a TenantName,
    ) -> Fut<'a, Result<Option<TenantId>, AuthError>> {
        Box::pin(async move {
            Ok((name.as_str() == "acme")
                .then(|| TenantId::new(ACME).ok())
                .flatten())
        })
    }

    fn record_login<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a Principal,
    ) -> Fut<'a, Result<String, AuthError>> {
        Box::pin(async { Ok("22222222-2222-4222-8222-222222222222".to_owned()) })
    }
}

fn app() -> Router {
    app_with(Authentication::Tokens(Arc::new(Authenticator::new(
        Arc::new(Verifier),
        Arc::new(Directory),
        ClaimSettings::default(),
    ))))
}

fn dev_app(role: Role) -> Result<Router, Box<dyn std::error::Error>> {
    Ok(app_with(Authentication::Dev(Box::new(AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME)?,
        tenant: TenantName::dev(),
        user_id: "33333333-3333-4333-8333-333333333333".to_owned(),
        subject: "dev".to_owned(),
        display_name: "Dev".to_owned(),
        role,
        api_key_id: None,
    }))))
}

fn app_with(auth: Authentication) -> Router {
    let extra = Secured::new()
        .route(
            MethodFilter::GET,
            "/things",
            &[Role::Viewer, Role::User],
            || async { "list" },
        )
        .route(MethodFilter::POST, "/things", &[Role::User], || async {
            "created"
        });
    let routes = v1(auth, extra);
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        routes,
        Arc::new(Metrics::new()),
    )
}

async fn call(
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> Result<(StatusCode, Value, String), Box<dyn std::error::Error>> {
    call_on(app(), method, path, headers).await
}

async fn call_on(
    router: Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> Result<(StatusCode, Value, String), Box<dyn std::error::Error>> {
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let response = router.oneshot(request.body(Body::empty())?).await?;
    let status = response.status();
    let raw =
        String::from_utf8_lossy(&response.into_body().collect().await?.to_bytes()).into_owned();
    Ok((
        status,
        serde_json::from_str(&raw).unwrap_or(Value::Null),
        raw,
    ))
}

async fn as_token(
    method: &str,
    path: &str,
    token: &str,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let header = format!("Bearer {token}");
    let (status, body, _) = call(method, path, &[("authorization", &header)]).await?;
    Ok((status, body))
}

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

struct Writer(Captured);

impl io::Write for Writer {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .0
            .lock()
            .map_err(|_| io::ErrorKind::Other)?
            .extend_from_slice(buf);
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
        assert!(
            tracing::subscriber::set_global_default(subscriber).is_ok(),
            "install test subscriber"
        );
        captured
    })
}

#[tokio::test]
async fn rejected_credentials_are_diagnosed_without_logging_secrets() -> TestResult {
    let captured = captured();
    let secret = "private-token-that-must-not-be-logged";
    let cases = [
        ("auth-reason-missing", &[][..], "missing_credentials"),
        (
            "auth-reason-format",
            &[("authorization", "Basic private-basic-secret")],
            "invalid_authorization_header",
        ),
        (
            "auth-reason-token",
            &[(
                "authorization",
                "Bearer private-token-that-must-not-be-logged",
            )],
            "invalid_token",
        ),
        (
            "auth-reason-verifier",
            &[("authorization", "Bearer diagnostic-verifier-secret")],
            "test_verifier_rejection",
        ),
        (
            "auth-reason-api-key",
            &[("x-api-key", "private-api-key-secret")],
            "api_key_not_supported",
        ),
    ];
    for (id, headers, reason) in cases {
        let mut all_headers = headers.to_vec();
        all_headers.push(("x-request-id", id));
        let (status, _, _) = call("GET", "/api/v1/me", &all_headers).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        let logs = String::from_utf8(captured.0.lock().map_err(|_| "log lock poisoned")?.clone())?;
        assert!(
            logs.lines()
                .any(|line| line.contains(id) && line.contains(reason)),
            "missing diagnostic for {id}: {logs}"
        );
        assert!(!logs.contains(secret));
        assert!(!logs.contains("private-basic-secret"));
        assert!(!logs.contains("diagnostic-verifier-secret"));
        assert!(!logs.contains("private-api-key-secret"));
    }
    Ok(())
}

#[tokio::test]
async fn me_describes_the_caller() -> TestResult {
    let (status, body) = as_token("GET", "/api/v1/me", "user").await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["subject"], "victor");
    assert_eq!(body["displayName"], "Victor");
    assert_eq!(body["tenant"], json!({"id": ACME, "name": "acme"}));
    assert_eq!(body["roles"], json!(["user"]));
    assert_eq!(body["authMethod"], "jwt");
    assert_eq!(body["devMode"], false);
    let (_, body) = as_token("GET", "/api/v1/me", "both").await?;
    assert_eq!(body["roles"], json!(["user"]), "the higher role wins");
    Ok(())
}

#[tokio::test]
async fn no_credentials_or_bad_ones_are_401_problems() -> TestResult {
    let (status, body, _) = call("GET", "/api/v1/me", &[]).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["status"], 401);
    assert!(body["traceId"].is_string());
    for header in [
        "Bearer expired",
        "Bearer ",
        "Bearer",
        "Basic dXNlcjpwYXNz",
        "bearer user x",
        "user",
    ] {
        let (status, _, _) = call("GET", "/api/v1/me", &[("authorization", header)]).await?;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{header:?}");
    }
    Ok(())
}

#[tokio::test]
async fn forbidden_and_unavailable_keep_their_meaning() -> TestResult {
    assert_eq!(
        as_token("GET", "/api/v1/me", "unknown-tenant").await?.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        as_token("GET", "/api/v1/me", "norole").await?.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        as_token("GET", "/api/v1/me", "outage").await?.0,
        StatusCode::SERVICE_UNAVAILABLE
    );
    Ok(())
}

#[tokio::test]
async fn the_role_check_follows_the_roles_of_each_operation() -> TestResult {
    // (method, path, token, expected)
    for (method, path, token, expected) in [
        ("GET", "/api/v1/things", "viewer", StatusCode::OK),
        ("GET", "/api/v1/things", "user", StatusCode::OK),
        ("POST", "/api/v1/things", "user", StatusCode::OK),
        ("POST", "/api/v1/things", "viewer", StatusCode::FORBIDDEN),
        ("POST", "/api/v1/things", "both", StatusCode::OK),
    ] {
        let (status, _) = as_token(method, path, token).await?;
        assert_eq!(status, expected, "{method} {path} as {token}");
    }
    // Anonymous callers are 401 everywhere, before any role is considered.
    for (method, path) in [
        ("GET", "/api/v1/things"),
        ("POST", "/api/v1/things"),
        ("GET", "/api/v1/me"),
    ] {
        assert_eq!(
            call(method, path, &[]).await?.0,
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_viewer_write_changes_nothing_and_is_a_problem() -> TestResult {
    let (status, body) = as_token("POST", "/api/v1/things", "viewer").await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["status"], 403);
    assert!(body["traceId"].is_string());
    Ok(())
}

#[tokio::test]
async fn api_keys_are_not_accepted_yet_and_both_headers_are_a_bad_request() -> TestResult {
    let (status, _, _) = call("GET", "/api/v1/me", &[("x-api-key", "trsk_abc_def")]).await?;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let both = [
        ("x-api-key", "trsk_abc_def"),
        ("authorization", "Bearer user"),
    ];
    assert_eq!(
        call("GET", "/api/v1/me", &both).await?.0,
        StatusCode::BAD_REQUEST
    );
    Ok(())
}

#[tokio::test]
async fn probes_and_unknown_paths_need_no_token() -> TestResult {
    assert_eq!(call("GET", "/healthz", &[]).await?.0, StatusCode::OK);
    assert_eq!(call("GET", "/readyz", &[]).await?.0, StatusCode::OK);
    assert_eq!(
        call("GET", "/api/v1/nothing", &[]).await?.0,
        StatusCode::NOT_FOUND
    );
    Ok(())
}

#[tokio::test]
async fn the_token_never_appears_in_a_response() -> TestResult {
    let secret = "unknown-tenant";
    let (_, _, raw) = call(
        "GET",
        "/api/v1/me",
        &[("authorization", &format!("Bearer {secret}"))],
    )
    .await?;
    assert!(!raw.contains(secret), "{raw}");
    Ok(())
}

#[tokio::test]
async fn dev_mode_runs_every_request_as_the_dev_user_and_ignores_credentials() -> TestResult {
    for headers in [
        vec![],
        vec![("authorization", "Bearer expired")],
        vec![("authorization", "Bearer viewer")],
        vec![("x-api-key", "trsk_abc_def")],
        vec![
            ("x-api-key", "trsk_abc_def"),
            ("authorization", "Bearer user"),
        ],
    ] {
        let (status, body, _) =
            call_on(dev_app(Role::User)?, "GET", "/api/v1/me", &headers).await?;
        assert_eq!(status, StatusCode::OK, "{headers:?}");
        assert_eq!(body["subject"], "dev");
        assert_eq!(body["tenant"]["name"], "demo");
        assert_eq!(body["roles"], json!(["user"]));
        assert_eq!(body["authMethod"], "dev");
        assert_eq!(body["devMode"], true);
    }
    Ok(())
}

#[tokio::test]
async fn dev_mode_still_applies_the_role_of_each_operation() -> TestResult {
    let (status, _, _) = call_on(dev_app(Role::User)?, "POST", "/api/v1/things", &[]).await?;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = call_on(dev_app(Role::Viewer)?, "POST", "/api/v1/things", &[]).await?;
    assert_eq!(status, StatusCode::FORBIDDEN);
    Ok(())
}
