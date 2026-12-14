//! `updatePackageTags` (task T8.3, REQ-PKG-004). The handler only translates
//! HTTP; the rules live in the application's [`PackageTags`] use case.

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Extension, Json,
    body::Bytes,
    extract::Path,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::Deserialize;
use tracersaurus_application::{
    auth::AuthContext,
    package_tags::{PackageTagError, PackageTags},
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{
    ApiError, FieldError, Secured,
    packages::{PackageResponse, view},
    projects::parse,
};

const WRITE: &[Role] = &[Role::User];

/// The package tag route, wired to `tags`.
pub fn routes(tags: Arc<PackageTags>) -> Secured {
    Secured::new().route(
        MethodFilter::PATCH,
        "/packages/{packageId}",
        WRITE,
        move |Extension(context): Extension<AuthContext>,
              Path(id): Path<String>,
              headers: HeaderMap,
              body: Bytes| {
            let tags = tags.clone();
            async move { update_package_tags(&tags, &context, &id, &headers, &body).await }
        },
    )
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct PackageTagsBody {
    tags: BTreeMap<String, String>,
}

fn problem(error: PackageTagError) -> ApiError {
    match error {
        PackageTagError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        PackageTagError::NotFound => ApiError::not_found(),
        PackageTagError::PreconditionRequired => ApiError::precondition_required(),
        PackageTagError::BadIfMatch => ApiError::bad_request(
            "If-Match must be one strong, quoted ETag; * and W/ are not accepted",
        ),
        PackageTagError::PreconditionFailed => ApiError::precondition_failed(),
        PackageTagError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// `PATCH /packages/{packageId}`: replace the tags of a package.
#[utoipa::path(
    patch,
    path = "/packages/{packageId}",
    operation_id = "updatePackageTags",
    params(("packageId" = String, Path, description = "The package")),
    request_body = PackageTagsBody,
    responses(
        (status = 200, description = "Updated", body = PackageResponse),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 412, description = "Precondition failed"),
        (status = 422, description = "Unprocessable"),
        (status = 428, description = "Precondition required"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn update_package_tags(
    tags: &PackageTags,
    context: &AuthContext,
    id: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: PackageTagsBody = parse(headers, body)?;
    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok());
    let package = tags
        .set(context, id, if_match, input.tags)
        .await
        .map_err(problem)?;
    let mut response = (StatusCode::OK, Json(view(&package))).into_response();
    if let Ok(value) = HeaderValue::from_str(&package.etag()) {
        response.headers_mut().insert(header::ETAG, value);
    }
    Ok(response)
}
