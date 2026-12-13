//! The API as the code documents it, for the drift check against
//! `api/openapi.yaml` (task T1.7, `tests/openapi_drift.rs`). The contract is the
//! source of truth; this document never replaces it. Add each handler to
//! `paths` and its types to `schemas` when it is written.

use utoipa::OpenApi;

use crate::auth::{Me, TenantView};

#[derive(OpenApi)]
#[openapi(paths(crate::auth::me), components(schemas(Me, TenantView)))]
struct ApiDoc;

/// The OpenAPI document of the operations documented in code so far.
pub fn document() -> utoipa::openapi::OpenApi {
    ApiDoc::openapi()
}
