//! Swagger UI and the API contract under `/swagger` (REQ-DOC-001, 002).
#![allow(clippy::unwrap_used)]

use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use http_body_util::BodyExt;
use tower::ServiceExt;
use tracersaurus_api::docs_routes;

async fn get(path: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    let response = docs_routes()
        .oneshot(Request::get(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

#[tokio::test]
async fn the_page_loads_its_files_from_this_server() {
    let (status, headers, page) = get("/swagger/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("swagger-ui"));
    let policy = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(policy.contains("default-src 'none'"), "{policy}");
    assert!(policy.contains("script-src 'self';"), "{policy}");
    assert!(policy.contains("frame-ancestors 'none'"), "{policy}");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");

    let (status, _, script) = get("/swagger/swagger-initializer.js").await;
    assert_eq!(status, StatusCode::OK);
    assert!(script.contains("/swagger/openapi.yaml"), "{script}");
    // No call to the public validator service.
    assert!(script.contains("\"validatorUrl\": \"none\""), "{script}");
}

#[tokio::test]
async fn the_spec_is_the_contract() {
    let (status, headers, spec) = get("/swagger/openapi.yaml").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/yaml");
    assert_eq!(spec, include_str!("../../../../api/openapi.yaml"));
}

#[tokio::test]
async fn the_short_path_redirects_and_unknown_files_are_not_found() {
    let (status, headers, _) = get("/swagger").await;
    assert_eq!(status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(headers[header::LOCATION], "/swagger/");
    assert_eq!(get("/swagger/nothing.js").await.0, StatusCode::NOT_FOUND);
}
