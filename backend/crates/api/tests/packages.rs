//! HTTP behavior of the package read operations (task T8.1): statuses, the
//! ETag, query checks, paging and roles, against a canned store.

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use serde_json::Value;
use tower::ServiceExt;
use tracersaurus_api::{
    Authentication, Limits, Metrics, package_routes, package_tag_routes, router_observed, v1,
};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    package_search::{
        PackageQuery, PackageSearch, PackageSearchRepository, PackageView, SearchError,
        TagKeyQuery, TagKeyUsage,
    },
    package_tags::{PackageTagError, PackageTagRepository, PackageTags},
    ports::{AuditEvent, AuditLog, Readiness},
};
use tracersaurus_domain::{Role, TenantId, TenantName};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Fut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const P1: &str = "11111111-1111-4111-8111-111111111111";

struct Ready;

impl Readiness for Ready {
    fn is_ready(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + '_>> {
        Box::pin(async { true })
    }
}

fn package(id: &str, name: &str) -> PackageView {
    PackageView {
        id: id.to_owned(),
        key: format!("pkg:npm/{name}@1.0.0"),
        purl: Some(format!("pkg:npm/{name}@1.0.0")),
        purl_missing: false,
        kind: "npm".to_owned(),
        namespace: None,
        name: name.to_owned(),
        version: Some("1.0.0".to_owned()),
        tags: BTreeMap::from([("license".to_owned(), "MIT".to_owned())]),
        dependent_count: 2,
        rev: 7,
    }
}

/// Three packages, always returned whole: the use case and the handler do the rest.
struct Canned;

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

impl PackageTagRepository for Canned {
    fn set_tags<'a>(
        &'a self,
        _: &'a TenantId,
        id: &'a str,
        expected_rev: i64,
        tags: &'a BTreeMap<String, String>,
    ) -> Fut<'a, Result<PackageView, PackageTagError>> {
        Box::pin(async move {
            if expected_rev != 7 {
                return Err(PackageTagError::PreconditionFailed);
            }
            Ok(PackageView {
                tags: tags.clone(),
                rev: 8,
                ..package(id, "a")
            })
        })
    }
}

impl PackageSearchRepository for Canned {
    fn search<'a>(
        &'a self,
        _: &'a TenantId,
        query: &'a PackageQuery,
    ) -> Fut<'a, Result<Vec<PackageView>, SearchError>> {
        Box::pin(async move {
            let all = vec![
                package(P1, "a"),
                package("22222222-2222-4222-8222-222222222222", "b"),
                package("33333333-3333-4333-8333-333333333333", "c"),
            ];
            Ok(all.into_iter().take(query.limit as usize + 1).collect())
        })
    }

    fn get<'a>(
        &'a self,
        _: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<PackageView>, SearchError>> {
        Box::pin(async move { Ok((id == P1).then(|| package(P1, "a"))) })
    }

    fn tag_keys<'a>(
        &'a self,
        _: &'a TenantId,
        query: &'a TagKeyQuery,
    ) -> Fut<'a, Result<Vec<TagKeyUsage>, SearchError>> {
        Box::pin(async move {
            let keys = ["commit", "license", "team"];
            Ok(keys
                .iter()
                .take(query.limit as usize + 1)
                .map(|k| TagKeyUsage {
                    key: (*k).to_owned(),
                    count: 1,
                })
                .collect())
        })
    }
}

fn app(role: Role) -> Router {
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
            package_routes(Arc::new(PackageSearch::new(Arc::new(Canned)))).merge(
                package_tag_routes(Arc::new(PackageTags::new(
                    Arc::new(Canned),
                    Arc::new(Quiet),
                ))),
            ),
        ),
        Arc::new(Metrics::new()),
    )
}

async fn get(
    role: Role,
    path: &str,
) -> Result<(StatusCode, Option<String>, Value), Box<dyn std::error::Error>> {
    let response = app(role)
        .oneshot(
            Request::builder()
                .uri(format!("/api/v1{path}"))
                .body(Body::empty())?,
        )
        .await?;
    let status = response.status();
    let etag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((
        status,
        etag,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

#[tokio::test]
async fn search_returns_the_contract_shape_to_viewers_and_users() -> TestResult {
    for role in [Role::Viewer, Role::User] {
        let (status, _, body) = get(role, "/packages?q=a").await?;
        assert_eq!(status, StatusCode::OK);
        let first = &body["items"][0];
        assert_eq!(first["type"], "npm");
        assert_eq!(first["purlMissing"], false);
        assert_eq!(first["dependentCount"], 2);
        assert_eq!(first["tags"]["license"], "MIT");
        assert!(first.get("licenses").is_none());
    }
    Ok(())
}

#[tokio::test]
async fn paging_gives_a_cursor_that_fits_only_its_sort() -> TestResult {
    let (_, _, page) = get(Role::User, "/packages?limit=2").await?;
    assert_eq!(page["items"].as_array().map(Vec::len), Some(2));
    let cursor = page["nextCursor"].as_str().ok_or("no cursor")?;
    let (status, _, _) = get(Role::User, &format!("/packages?limit=2&cursor={cursor}")).await?;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = get(
        Role::User,
        &format!("/packages?limit=2&sort=-version&cursor={cursor}"),
    )
    .await?;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    Ok(())
}

#[tokio::test]
async fn bad_queries_are_400() -> TestResult {
    for bad in [
        "/packages?purl=nope",
        "/packages?purl=pkg:pypi/team/requests@1",
        "/packages?sort=colour",
        "/packages?nope=1",
        "/packages?limit=0",
        "/packages?tag=Bad%20Key",
        "/packages?cursor=!!",
        "/tag-keys?scope=other",
        "/tag-keys?sort=count",
    ] {
        let (status, _, _) = get(Role::User, bad).await?;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
    }
    Ok(())
}

#[tokio::test]
async fn get_package_has_an_etag_and_unknown_ones_are_404() -> TestResult {
    let (status, etag, body) = get(Role::Viewer, &format!("/packages/{P1}")).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(etag.as_deref(), Some("\"7\""));
    assert_eq!(body["id"], P1);
    for missing in [
        "/packages/22222222-2222-4222-8222-222222222222",
        "/packages/nope",
    ] {
        let (status, _, _) = get(Role::Viewer, missing).await?;
        assert_eq!(status, StatusCode::NOT_FOUND, "{missing}");
    }
    Ok(())
}

#[tokio::test]
async fn tag_keys_page_with_a_key_cursor() -> TestResult {
    let (status, _, page) = get(Role::Viewer, "/tag-keys?scope=packages&q=l&limit=2").await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["items"][0]["key"], "commit");
    assert!(page["nextCursor"].is_string());
    Ok(())
}

async fn patch(
    role: Role,
    path: &str,
    if_match: Option<&str>,
    body: &str,
) -> Result<(StatusCode, Option<String>, Value), Box<dyn std::error::Error>> {
    let mut request = Request::builder()
        .method("PATCH")
        .uri(format!("/api/v1{path}"))
        .header("content-type", "application/json");
    if let Some(tag) = if_match {
        request = request.header("if-match", tag);
    }
    let response = app(role)
        .oneshot(request.body(Body::from(body.to_owned()))?)
        .await?;
    let status = response.status();
    let etag = response
        .headers()
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = response.into_body().collect().await?.to_bytes();
    Ok((
        status,
        etag,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    ))
}

#[tokio::test]
async fn tagging_replaces_the_tags_and_returns_the_new_etag() -> TestResult {
    let body = r#"{"tags": {"license-file": "https://example.org/lodash/LICENSE"}}"#;
    let path = format!("/packages/{P1}");
    let (status, etag, package) = patch(Role::User, &path, Some("\"7\""), body).await?;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(etag.as_deref(), Some("\"8\""));
    assert_eq!(
        package["tags"]["license-file"],
        "https://example.org/lodash/LICENSE"
    );
    assert!(
        package["tags"].get("license").is_none(),
        "replaced, not merged"
    );
    // GET and PATCH share the path.
    let (status, _, _) = get(Role::Viewer, &path).await?;
    assert_eq!(status, StatusCode::OK);
    Ok(())
}

#[tokio::test]
async fn the_checks_come_in_the_documented_order() -> TestResult {
    let path = format!("/packages/{P1}");
    let ok = r#"{"tags": {"a": "b"}}"#;
    let bad_tags = r#"{"tags": {"Bad Key": "b"}}"#;
    let cases: [(Role, &str, Option<&str>, &str, StatusCode); 8] = [
        (
            Role::Viewer,
            &path,
            Some("\"7\""),
            ok,
            StatusCode::FORBIDDEN,
        ),
        (
            Role::User,
            "/packages/22222222-2222-4222-8222-222222222222",
            Some("\"7\""),
            ok,
            StatusCode::NOT_FOUND,
        ),
        (
            Role::User,
            &path,
            None,
            ok,
            StatusCode::PRECONDITION_REQUIRED,
        ),
        (Role::User, &path, Some("*"), ok, StatusCode::BAD_REQUEST),
        (
            Role::User,
            &path,
            Some("\"3\""),
            ok,
            StatusCode::PRECONDITION_FAILED,
        ),
        (
            Role::User,
            &path,
            Some("\"3\""),
            bad_tags,
            StatusCode::PRECONDITION_FAILED,
        ),
        (
            Role::User,
            &path,
            Some("\"7\""),
            bad_tags,
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
        (
            Role::User,
            &path,
            Some("\"7\""),
            r#"{"tags": {}, "other": 1}"#,
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ];
    for (role, path, tag, body, expected) in cases {
        let (status, _, _) = patch(role, path, tag, body).await?;
        assert_eq!(status, expected, "{path} {tag:?} {body}");
    }
    Ok(())
}
