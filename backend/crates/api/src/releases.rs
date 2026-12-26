//! `registerRelease` (REQ-VER-009 to 011): one call for a pipeline that names
//! the project, service, version and optionally a stage. The handler only
//! translates HTTP; the rules live in the application's [`Releases`] use case.

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Extension,
    body::Bytes,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
    routing::MethodFilter,
};
use serde::Deserialize;
use tracersaurus_application::{
    auth::AuthContext,
    releases::{NewRelease, ReleaseError, Releases},
    stage_events::StageEvents,
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{
    ApiError, FieldError, Secured,
    projects::{parse, time},
    versions::{VersionView, with_etag},
};

const WRITE: &[Role] = &[Role::User];

/// The release route, wired to `releases`; `events` gives the status in the answer.
pub fn routes(releases: Arc<Releases>, events: Arc<StageEvents>) -> Secured {
    Secured::new().route(
        MethodFilter::POST,
        "/releases",
        WRITE,
        move |Extension(context): Extension<AuthContext>, headers: HeaderMap, body: Bytes| {
            let (releases, events) = (releases.clone(), events.clone());
            async move { register_release(&releases, &events, &context, &headers, &body).await }
        },
    )
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ReleaseRegisterBody {
    project: String,
    service: String,
    version: String,
    #[schema(nullable = false)]
    stage: Option<String>,
    #[schema(nullable = false)]
    date: Option<String>,
    #[schema(nullable = false)]
    kind: Option<String>,
    #[schema(nullable = false)]
    release_notes: Option<String>,
    #[schema(nullable = false)]
    tags: Option<BTreeMap<String, String>>,
}

fn problem(error: ReleaseError) -> ApiError {
    match error {
        ReleaseError::Invalid { problems, allowed } => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        )
        .with_allowed(allowed),
        ReleaseError::AlreadyReleased(at) => ApiError::stage_already_released(&time(at)),
        ReleaseError::VersionArchived => ApiError::version_archived(),
        ReleaseError::Conflict(detail) => ApiError::conflict(detail),
        ReleaseError::Raced => ApiError::conflict("the release was changed at the same time"),
        ReleaseError::Quota(exceeded) => ApiError::quota_exceeded(exceeded),
        ReleaseError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// `POST /releases`: register a version, and optionally its release or plan at a stage.
#[utoipa::path(
    post,
    path = "/releases",
    operation_id = "registerRelease",
    request_body = ReleaseRegisterBody,
    responses(
        (status = 200, description = "The version existed", body = VersionView),
        (status = 201, description = "The version was created", body = VersionView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn register_release(
    releases: &Releases,
    events: &StageEvents,
    context: &AuthContext,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: ReleaseRegisterBody = parse(headers, body)?;
    let done = releases
        .register(
            context,
            NewRelease {
                project: input.project,
                service: input.service,
                version: input.version,
                stage: input.stage,
                date: input.date,
                kind: input.kind,
                release_notes: input.release_notes,
                tags: input.tags,
            },
        )
        .await
        .map_err(problem)?;
    if !done.created {
        return with_etag(events, context, StatusCode::OK, &done.version).await;
    }
    let mut response = with_etag(events, context, StatusCode::CREATED, &done.version).await?;
    let location = format!("/api/v1/service-versions/{}", done.version.id);
    if let Ok(value) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    Ok(response)
}
