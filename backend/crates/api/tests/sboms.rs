//! HTTP behavior of the SBOM operations (task T7.1): statuses, headers, the
//! size limit, roles and the check order, against an in-memory store.

use std::{
    sync::{Arc, Mutex},
    time::UNIX_EPOCH,
};
use tracersaurus_application::read_only::{ArchivedProjects, Owner, Unreachable};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use tracersaurus_api::{Authentication, Limits, Metrics, router_observed, sbom_routes, v1};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, Readiness},
    projects::Actor,
    quotas::{QuotaError, QuotaLimits, QuotaUsage, Quotas, Resource},
    sboms::{
        NewSbom, SbomAfter, SbomContent, SbomError, SbomItem, SbomRepository, SbomStatus, Sboms,
        StoreOutcome,
    },
};
use tracersaurus_domain::{Role, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const V1: &str = "11111111-1111-4111-8111-111111111111";
const ARCHIVED: &str = "22222222-2222-4222-8222-222222222222";
const CYCLONEDX: &str = "application/vnd.cyclonedx+json";
const SPDX: &str = "application/spdx+json";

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

/// Revisions of V1 in memory: the bytes and the item. The same bytes twice are
/// one revision.
#[derive(Default)]
struct Store(Mutex<Vec<(Vec<u8>, SbomItem)>>);

impl ArchivedProjects for Store {
    fn in_archived_project<'a>(
        &'a self,
        _: &'a TenantId,
        _: Owner<'a>,
    ) -> Fut<'a, Result<bool, Unreachable>> {
        Box::pin(async { Ok(false) })
    }
}

impl SbomRepository for Store {
    fn version_state<'a>(
        &'a self,
        _: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<bool>, SbomError>> {
        Box::pin(async move {
            Ok(match id {
                V1 => Some(false),
                ARCHIVED => Some(true),
                _ => None,
            })
        })
    }

    fn store<'a>(
        &'a self,
        _: &'a TenantId,
        version: &'a str,
        sbom: NewSbom,
        actor: Actor,
    ) -> Fut<'a, Result<(SbomItem, StoreOutcome), SbomError>> {
        Box::pin(async move {
            let mut all = self.0.lock().map_err(|_| SbomError::Unavailable)?;
            if let Some((_, found)) = all.iter().find(|(bytes, _)| *bytes == sbom.bytes) {
                return Ok((found.clone(), StoreOutcome::Existing));
            }
            let n = all.len() + 1;
            let item = SbomItem {
                id: format!("00000000-0000-4000-8000-{n:012}"),
                service_version_id: version.to_owned(),
                format: sbom.header.format,
                spec_version: Some(sbom.header.spec_version),
                sha256: "ab".repeat(32),
                size_bytes: i64::try_from(sbom.bytes.len()).unwrap_or(0),
                status: SbomStatus::Pending,
                component_count: None,
                licenses: Vec::new(),
                error: None,
                current: false,
                uploaded_at: UNIX_EPOCH + std::time::Duration::from_secs(1_800_000_000 + n as u64),
                uploaded_by: actor,
            };
            all.push((sbom.bytes, item.clone()));
            Ok((item, StoreOutcome::Created))
        })
    }

    fn list<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a str,
        limit: u32,
        _: Option<&'a SbomAfter>,
    ) -> Fut<'a, Result<Vec<SbomItem>, SbomError>> {
        Box::pin(async move {
            let all = self.0.lock().map_err(|_| SbomError::Unavailable)?;
            Ok(all
                .iter()
                .rev()
                .take(limit as usize)
                .map(|(_, item)| item.clone())
                .collect())
        })
    }

    fn get<'a>(
        &'a self,
        _: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<SbomItem>, SbomError>> {
        Box::pin(async move {
            let all = self.0.lock().map_err(|_| SbomError::Unavailable)?;
            Ok(all
                .iter()
                .find(|(_, item)| item.id == id)
                .map(|(_, item)| item.clone()))
        })
    }

    fn content<'a>(
        &'a self,
        _: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<SbomContent>, SbomError>> {
        Box::pin(async move {
            let all = self.0.lock().map_err(|_| SbomError::Unavailable)?;
            Ok(all
                .iter()
                .find(|(_, item)| item.id == id)
                .map(|(bytes, item)| SbomContent {
                    bytes: bytes.clone(),
                    media_type: item.format.media_type().to_owned(),
                    sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
                        .to_owned(),
                }))
        })
    }
}

fn app(role: Role, store: Arc<Store>) -> Router {
    app_with(role, Sboms::new(store, Arc::new(Quiet)))
}

fn app_with(role: Role, sboms: Sboms) -> Router {
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: TenantId::new(ACME).unwrap_or_else(|e| unreachable!("{e}")),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: "user-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role,
        api_key_id: None,
    };
    router_observed(
        Limits::default(),
        Arc::new(Ready),
        v1(
            Authentication::Dev(Box::new(context)),
            sbom_routes(Arc::new(sboms)),
        ),
        Arc::new(Metrics::new()),
    )
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    bytes: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or(Value::Null)
    }
}

async fn send(app: Router, request: Request<Body>) -> Result<Reply, Box<dyn std::error::Error>> {
    let response = app.oneshot(request).await?;
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = response.into_body().collect().await?.to_bytes().to_vec();
    Ok(Reply {
        status,
        headers,
        bytes,
    })
}

fn cyclonedx(extra: &str) -> String {
    format!(r#"{{"bomFormat":"CycloneDX","specVersion":"1.5","components":[{extra}]}}"#)
}

fn spdx() -> String {
    r#"{"spdxVersion":"SPDX-2.3","packages":[]}"#.to_owned()
}

async fn upload(
    role: Role,
    store: &Arc<Store>,
    version: &str,
    media: Option<&str>,
    body: String,
) -> Result<Reply, Box<dyn std::error::Error>> {
    let mut request = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/service-versions/{version}/sboms"));
    if let Some(media) = media {
        request = request.header(header::CONTENT_TYPE, media);
    }
    send(app(role, store.clone()), request.body(Body::from(body))?).await
}

async fn get(
    role: Role,
    store: &Arc<Store>,
    path: &str,
) -> Result<Reply, Box<dyn std::error::Error>> {
    send(
        app(role, store.clone()),
        Request::builder()
            .uri(format!("/api/v1{path}"))
            .body(Body::empty())?,
    )
    .await
}

#[tokio::test]
async fn a_new_file_is_202_with_a_location_and_the_same_file_again_is_200() -> TestResult {
    let store = Arc::new(Store::default());
    let first = upload(Role::User, &store, V1, Some(CYCLONEDX), cyclonedx("")).await?;
    assert_eq!(first.status, StatusCode::ACCEPTED);
    let body = first.json();
    assert_eq!(body["status"], "pending");
    assert_eq!(body["format"], "cyclonedx");
    assert_eq!(body["specVersion"], "1.5");
    assert_eq!(body["current"], false);
    assert_eq!(body["serviceVersionId"], V1);
    assert_eq!(body["uploadedBy"]["displayName"], "Release Manager");
    assert!(body.get("error").is_none());
    assert!(body.get("componentCount").is_none());
    let id = body["id"].as_str().ok_or("no id")?;
    assert_eq!(
        first
            .headers
            .get(header::LOCATION)
            .and_then(|v| v.to_str().ok()),
        Some(format!("/api/v1/sboms/{id}").as_str())
    );
    let again = upload(Role::User, &store, V1, Some(CYCLONEDX), cyclonedx("")).await?;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(again.json()["id"], id);
    Ok(())
}

#[tokio::test]
async fn spdx_is_accepted_and_the_media_type_may_carry_a_charset() -> TestResult {
    let store = Arc::new(Store::default());
    let reply = upload(
        Role::User,
        &store,
        V1,
        Some("application/spdx+json; charset=utf-8"),
        spdx(),
    )
    .await?;
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    assert_eq!(reply.json()["format"], "spdx");
    Ok(())
}

#[tokio::test]
async fn refusals_have_their_status_and_store_nothing() -> TestResult {
    let store = Arc::new(Store::default());
    let cases: Vec<(&str, Option<&str>, String, StatusCode)> = vec![
        (
            "no content type",
            None,
            cyclonedx(""),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            "plain json",
            Some("application/json"),
            cyclonedx(""),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
        ),
        (
            "not json",
            Some(CYCLONEDX),
            "<xml/>".to_owned(),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "empty",
            Some(CYCLONEDX),
            String::new(),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "a json array",
            Some(CYCLONEDX),
            "[1]".to_owned(),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "no format fields",
            Some(CYCLONEDX),
            "{}".to_owned(),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "wrong format for the type",
            Some(SPDX),
            cyclonedx(""),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "old spec",
            Some(CYCLONEDX),
            r#"{"bomFormat":"CycloneDX","specVersion":"1.2"}"#.to_owned(),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            "spec version is not a string",
            Some(CYCLONEDX),
            r#"{"bomFormat":"CycloneDX","specVersion":1.5}"#.to_owned(),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ];
    for (what, media, body, expected) in cases {
        let reply = upload(Role::User, &store, V1, media, body).await?;
        assert_eq!(reply.status, expected, "{what}");
        let problem = reply.json();
        assert_eq!(problem["status"], expected.as_u16(), "{what}");
    }
    let archived = upload(Role::User, &store, ARCHIVED, Some(CYCLONEDX), cyclonedx("")).await?;
    assert_eq!(archived.status, StatusCode::CONFLICT);
    let missing = upload(
        Role::User,
        &store,
        "99999999-9999-4999-8999-999999999999",
        Some(CYCLONEDX),
        cyclonedx(""),
    )
    .await?;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    let bad_id = upload(Role::User, &store, "nope", Some(CYCLONEDX), cyclonedx("")).await?;
    assert_eq!(bad_id.status, StatusCode::NOT_FOUND);
    assert!(store.0.lock().map_err(|e| e.to_string())?.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_body_over_ten_mib_is_413_and_one_over_one_mib_is_accepted() -> TestResult {
    let store = Arc::new(Store::default());
    // 2 MiB of components: far above the 1 MiB of other operations.
    let big = cyclonedx(&format!("\"{}\"", "x".repeat(2 * 1024 * 1024)));
    let reply = upload(Role::User, &store, V1, Some(CYCLONEDX), big).await?;
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    let huge = cyclonedx(&format!("\"{}\"", "x".repeat(10 * 1024 * 1024)));
    let reply = upload(Role::User, &store, V1, Some(CYCLONEDX), huge).await?;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(reply.json()["status"], 413);
    assert_eq!(store.0.lock().map_err(|e| e.to_string())?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn viewers_read_but_cannot_upload() -> TestResult {
    let store = Arc::new(Store::default());
    let denied = upload(Role::Viewer, &store, V1, Some(CYCLONEDX), cyclonedx("")).await?;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let made = upload(Role::User, &store, V1, Some(CYCLONEDX), cyclonedx("")).await?;
    let id = made.json()["id"].as_str().ok_or("no id")?.to_owned();
    for path in [
        format!("/service-versions/{V1}/sboms"),
        format!("/sboms/{id}"),
        format!("/sboms/{id}/content"),
    ] {
        let reply = get(Role::Viewer, &store, &path).await?;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn download_returns_the_bytes_with_digest_and_nosniff() -> TestResult {
    let store = Arc::new(Store::default());
    let body = cyclonedx("");
    let made = upload(Role::User, &store, V1, Some(CYCLONEDX), body.clone()).await?;
    let id = made.json()["id"].as_str().ok_or("no id")?.to_owned();
    let reply = get(Role::Viewer, &store, &format!("/sboms/{id}/content")).await?;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.bytes, body.as_bytes());
    let value = |name: &str| {
        reply
            .headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    assert_eq!(value("content-type").as_deref(), Some(CYCLONEDX));
    // sha-256 of "abc", base64.
    assert_eq!(
        value("digest").as_deref(),
        Some("sha-256=ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0=")
    );
    assert_eq!(value("x-content-type-options").as_deref(), Some("nosniff"));
    assert_eq!(
        value("content-disposition").as_deref(),
        Some(
            "attachment; filename=\"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad.json\""
        )
    );
    Ok(())
}

#[tokio::test]
async fn unknown_sboms_and_versions_are_404() -> TestResult {
    let store = Arc::new(Store::default());
    for path in [
        "/sboms/99999999-9999-4999-8999-999999999999".to_owned(),
        "/sboms/nope".to_owned(),
        "/sboms/99999999-9999-4999-8999-999999999999/content".to_owned(),
        "/service-versions/99999999-9999-4999-8999-999999999999/sboms".to_owned(),
    ] {
        let reply = get(Role::User, &store, &path).await?;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
    Ok(())
}

#[tokio::test]
async fn the_list_is_newest_first_and_pages() -> TestResult {
    let store = Arc::new(Store::default());
    for n in 0..3 {
        upload(
            Role::User,
            &store,
            V1,
            Some(CYCLONEDX),
            cyclonedx(&format!("{n}")),
        )
        .await?;
    }
    let page = get(
        Role::User,
        &store,
        &format!("/service-versions/{V1}/sboms?limit=2"),
    )
    .await?;
    assert_eq!(page.status, StatusCode::OK);
    let body = page.json();
    let items = body["items"].as_array().ok_or("no items")?;
    assert_eq!(items.len(), 2);
    assert!(items[0]["uploadedAt"].as_str() > items[1]["uploadedAt"].as_str());
    let cursor = body["nextCursor"].as_str().ok_or("no cursor")?;
    let next = get(
        Role::User,
        &store,
        &format!("/service-versions/{V1}/sboms?limit=2&cursor={cursor}"),
    )
    .await?;
    assert_eq!(next.status, StatusCode::OK);
    let bad = get(
        Role::User,
        &store,
        &format!("/service-versions/{V1}/sboms?cursor=!!"),
    )
    .await?;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    Ok(())
}

struct Used(u64);

impl QuotaUsage for Used {
    fn used<'a>(&'a self, _: &'a TenantId, _: Resource) -> Fut<'a, Result<u64, QuotaError>> {
        Box::pin(async move { Ok(self.0) })
    }
}

async fn upload_with(
    limits: QuotaLimits,
    used: u64,
    body: String,
) -> Result<Reply, Box<dyn std::error::Error>> {
    let store = Arc::new(Store::default());
    let quotas = Quotas::new(Arc::new(Used(used)), limits);
    let sboms = Sboms::new(store.clone(), Arc::new(Quiet)).with_quotas(Arc::new(quotas));
    let request = Request::builder()
        .method("POST")
        .uri(format!("/api/v1/service-versions/{V1}/sboms"))
        .header(header::CONTENT_TYPE, CYCLONEDX)
        .body(Body::from(body))?;
    let reply = send(app_with(Role::User, sboms), request).await?;
    assert!(
        store.0.lock().map_err(|e| e.to_string())?.is_empty(),
        "a refused upload stores nothing"
    );
    Ok(reply)
}

/// The tenant limits on SBOMs (task T1.15): the count answers 429, the stored
/// bytes 413, and each problem names its limit.
#[tokio::test]
async fn an_sbom_beyond_the_count_limit_is_429_and_names_the_limit() -> TestResult {
    let reply = upload_with(
        QuotaLimits {
            sboms: 5,
            ..QuotaLimits::default()
        },
        5,
        cyclonedx(""),
    )
    .await?;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    let body = reply.json();
    assert_eq!(
        body["type"],
        "https://tracersaurus.dev/problems/quota-exceeded"
    );
    assert!(
        body["detail"]
            .as_str()
            .is_some_and(|d| d.contains("sboms") && d.contains('5')),
        "{body}"
    );
    Ok(())
}

#[tokio::test]
async fn an_sbom_beyond_the_stored_bytes_limit_is_413_and_names_the_limit() -> TestResult {
    let reply = upload_with(
        QuotaLimits {
            sbom_bytes: 1_000,
            ..QuotaLimits::default()
        },
        990,
        cyclonedx(""),
    )
    .await?;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    let body = reply.json();
    assert!(
        body["detail"]
            .as_str()
            .is_some_and(|d| d.contains("sbom-bytes")),
        "{body}"
    );
    Ok(())
}
