//! Swagger UI and the API contract under `/swagger` (REQ-DOC-001, 002).
//!
//! Static files only: the contract `api/openapi.yaml` and the Swagger UI
//! embedded in the binary. No tenant data passes here; the gateway asks for a
//! browser login before a request reaches it (ADR 0026).

use std::sync::Arc;

use axum::{
    Router,
    extract::Path,
    http::{HeaderValue, header},
    response::{IntoResponse, Redirect, Response},
    routing::get,
};
use utoipa_swagger_ui::Config;

use crate::ApiError;

const SPEC: &str = include_str!("../../../../api/openapi.yaml");
const SPEC_URL: &str = "/swagger/openapi.yaml";

/// Scripts only from this server; the UI sets inline styles and `data:` icons.
const POLICY: &str = "default-src 'none'; script-src 'self'; \
    style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' data:; \
    connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// The routes of `/swagger`.
pub fn routes() -> Router {
    let config = Arc::new(Config::new([SPEC_URL]).validator_url("none"));
    let file = move |name: String| {
        let config = config.clone();
        async move { ui_file(&name, config) }
    };
    let index = file.clone();
    Router::new()
        .route(
            "/swagger",
            get(|| async { Redirect::permanent("/swagger/") }),
        )
        .route("/swagger/", get(move || index(String::new())))
        .route(SPEC_URL, get(spec))
        .route(
            "/swagger/{*file}",
            get(move |Path(name): Path<String>| file(name)),
        )
}

async fn spec() -> Response {
    secured("application/yaml", SPEC.into_response())
}

fn ui_file(name: &str, config: Arc<Config<'static>>) -> Response {
    match utoipa_swagger_ui::serve(name, config) {
        Ok(Some(file)) => secured(&file.content_type, file.bytes.into_owned().into_response()),
        Ok(None) => ApiError::not_found().into_response(),
        Err(error) => {
            tracing::error!(%error, "cannot serve a Swagger UI file");
            ApiError::not_found().into_response()
        }
    }
}

fn secured(content_type: &str, mut response: Response) -> Response {
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(content_type) {
        headers.insert(header::CONTENT_TYPE, value);
    }
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(POLICY),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    response
}
