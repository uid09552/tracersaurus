//! The service version operations (task T4.1): `listServiceVersions`,
//! `putServiceVersion`, `getServiceVersion` and `updateServiceVersion`. Handlers
//! only translate HTTP; the rules live in the application's [`Versions`] use
//! case. Body and `If-Match` are checked in the order the contract promises.

use std::{collections::BTreeMap, sync::Arc, time::SystemTime};

use axum::{
    Extension, Json,
    body::Bytes,
    extract::Path,
    http::Uri,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize};
use tracersaurus_application::{
    auth::AuthContext,
    stage_events::{StageEventError, StageEvents, StageStatusItem},
    versions::{
        VersionError, VersionItem, VersionPatch, VersionPut, VersionQuery, VersionSort, Versions,
    },
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, Page, QuerySpec, Secured,
    projects::{Audit, audit_of, parse, time},
    services::a_string,
};

const VERSION_QUERY: QuerySpec = QuerySpec {
    sorts: &["createdAt", "version"],
    default_sort: "-createdAt",
    filters: &[("includeArchived", false), ("tag", true)],
};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// The four version routes, wired to `versions`.
pub fn routes(versions: Arc<Versions>, events: Arc<StageEvents>) -> Secured {
    let (for_list, for_put, for_get, for_update) = (
        (versions.clone(), events.clone()),
        (versions.clone(), events.clone()),
        (versions.clone(), events.clone()),
        (versions, events),
    );
    Secured::new()
        .route(
            MethodFilter::GET,
            "/services/{serviceId}/versions",
            READ,
            move |Extension(context): Extension<AuthContext>,
                  Path(service): Path<String>,
                  uri: Uri| {
                let (versions, events) = for_list.clone();
                async move { list_versions(&versions, &events, &context, &service, &uri).await }
            },
        )
        .route(
            MethodFilter::PUT,
            "/services/{serviceId}/versions/{version}",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path((service, version)): Path<(String, String)>,
                  headers: HeaderMap,
                  body: Bytes| {
                let (versions, events) = for_put.clone();
                async move {
                    put_version(&versions, &events, &context, &service, &version, &headers, &body)
                        .await
                }
            },
        )
        .route(
            MethodFilter::GET,
            "/service-versions/{serviceVersionId}",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>| {
                let (versions, events) = for_get.clone();
                async move { get_version(&versions, &events, &context, &id).await }
            },
        )
        .route(
            MethodFilter::PATCH,
            "/service-versions/{serviceVersionId}",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(id): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let (versions, events) = for_update.clone();
                async move { update_version(&versions, &events, &context, &id, &headers, &body).await }
            },
        )
}

/// The status of a version at one stage, derived from its stage events.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StageStatusView {
    stage_id: String,
    stage_name: String,
    requirement: String,
    state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    planned_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    actual_at: Option<String>,
    /// Set while a released version is rolled back from the stage. `state` stays `released`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = crate::services::a_string)]
    rolled_back_at: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VersionView {
    id: String,
    service_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    service_name: Option<String>,
    project_id: String,
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    release_notes: Option<String>,
    tags: BTreeMap<String, String>,
    stages: Vec<StageStatusView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    current_sbom_id: Option<String>,
    /// The actual time of the live release at the release-of-record stage; absent until then.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = a_string)]
    released_at: Option<String>,
    archived: bool,
    audit: Audit,
}

pub(crate) fn stage_status_view(
    s: &tracersaurus_application::stage_events::StageStatusItem,
) -> StageStatusView {
    StageStatusView {
        stage_id: s.stage_id.clone(),
        stage_name: s.stage_name.clone(),
        requirement: s.requirement.as_str().to_owned(),
        state: s.state.as_str().to_owned(),
        planned_date: s.planned_date.clone(),
        actual_at: s.actual_at.map(time),
        rolled_back_at: s.rolled_back_at.map(time),
    }
}

/// The version with its derived status per stage and its release time.
pub(crate) async fn view(
    events: &StageEvents,
    context: &AuthContext,
    version: &VersionItem,
) -> Result<VersionView, ApiError> {
    let status = events
        .status(context, &version.id)
        .await
        .map_err(status_problem)?;
    Ok(view_of(version, status))
}

/// [`view`] of many versions, with their stage histories read together.
pub(crate) async fn views(
    events: &StageEvents,
    context: &AuthContext,
    versions: &[VersionItem],
) -> Result<Vec<VersionView>, ApiError> {
    let ids: Vec<String> = versions.iter().map(|v| v.id.clone()).collect();
    let mut statuses = events
        .statuses_of(context, &ids)
        .await
        .map_err(status_problem)?;
    versions
        .iter()
        .map(|version| {
            let status = statuses
                .remove(&version.id)
                .ok_or_else(ApiError::not_found)?;
            Ok(view_of(version, status))
        })
        .collect()
}

fn status_problem(error: StageEventError) -> ApiError {
    match error {
        StageEventError::NotFound => ApiError::not_found(),
        _ => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

fn view_of(
    version: &VersionItem,
    (stages, released_at): (Vec<StageStatusItem>, Option<SystemTime>),
) -> VersionView {
    VersionView {
        id: version.id.clone(),
        service_id: version.service_id.clone(),
        service_name: Some(version.service_name.clone()),
        project_id: version.project_id.clone(),
        version: version.version.clone(),
        release_notes: version.release_notes.clone(),
        tags: version.tags.clone(),
        stages: stages.iter().map(stage_status_view).collect(),
        current_sbom_id: None,
        released_at: released_at.map(time),
        archived: version.archived,
        audit: audit_of(version.created_at, &version.created_by, version.updated_at),
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct VersionPutBody {
    #[schema(nullable = false)]
    release_notes: Option<String>,
    #[schema(nullable = false)]
    tags: Option<BTreeMap<String, String>>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct VersionUpdateBody {
    #[schema(nullable = false)]
    release_notes: Option<String>,
    #[schema(nullable = false)]
    tags: Option<BTreeMap<String, String>>,
    #[schema(nullable = false)]
    archived: Option<bool>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct VersionPage {
    items: Vec<VersionView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

fn problem(error: VersionError) -> ApiError {
    match error {
        VersionError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        VersionError::NotFound => ApiError::not_found(),
        VersionError::Archived => ApiError::version_archived(),
        VersionError::ProjectArchived => {
            ApiError::conflict(tracersaurus_application::read_only::ARCHIVED_PROJECT)
        }
        VersionError::Conflict => ApiError::conflict("the version was changed at the same time"),
        VersionError::PreconditionRequired => ApiError::precondition_required(),
        VersionError::BadIfMatch => ApiError::bad_request(
            "If-Match must be one strong, quoted ETag; * and W/ are not accepted",
        ),
        VersionError::PreconditionFailed => ApiError::precondition_failed(),
        VersionError::BadCursor => ApiError::invalid_cursor(),
        VersionError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// A bad filter is the client's query (400), not a body that broke a rule.
fn query_problem(error: VersionError) -> ApiError {
    match error {
        VersionError::Invalid(problems) => ApiError::validation(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        other => problem(other),
    }
}

pub(crate) async fn with_etag(
    events: &StageEvents,
    context: &AuthContext,
    status: StatusCode,
    version: &VersionItem,
) -> Result<Response, ApiError> {
    let mut response = (status, Json(view(events, context, version).await?)).into_response();
    if let Ok(value) = HeaderValue::from_str(&version.etag()) {
        response.headers_mut().insert(header::ETAG, value);
    }
    Ok(response)
}

fn if_match(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok())
}

/// `PUT /services/{serviceId}/versions/{version}`: create or update by version string.
#[utoipa::path(
    put,
    path = "/services/{serviceId}/versions/{version}",
    operation_id = "putServiceVersion",
    params(
        ("serviceId" = String, Path, description = "The service"),
        ("version" = String, Path, description = "Version string, percent-encoded"),
    ),
    request_body = VersionPutBody,
    responses(
        (status = 200, description = "Updated", body = VersionView),
        (status = 201, description = "Created", body = VersionView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 412, description = "Precondition failed"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn put_version(
    versions: &Versions,
    events: &StageEvents,
    context: &AuthContext,
    service: &str,
    version: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: VersionPutBody = parse(headers, body)?;
    let (item, created) = versions
        .put(
            context,
            service,
            version,
            if_match(headers),
            VersionPut {
                release_notes: input.release_notes,
                tags: input.tags,
            },
        )
        .await
        .map_err(problem)?;
    if !created {
        return with_etag(events, context, StatusCode::OK, &item).await;
    }
    let mut response = with_etag(events, context, StatusCode::CREATED, &item).await?;
    if let Ok(value) = HeaderValue::from_str(&format!("/api/v1/service-versions/{}", item.id)) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    Ok(response)
}

/// `GET /service-versions/{serviceVersionId}`.
#[utoipa::path(
    get,
    path = "/service-versions/{serviceVersionId}",
    operation_id = "getServiceVersion",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    responses(
        (status = 200, description = "The version", body = VersionView),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_version(
    versions: &Versions,
    events: &StageEvents,
    context: &AuthContext,
    id: &str,
) -> Result<Response, ApiError> {
    let version = versions.get(context, id).await.map_err(problem)?;
    with_etag(events, context, StatusCode::OK, &version).await
}

/// `PATCH /service-versions/{serviceVersionId}`: release notes, tags, archive or restore.
#[utoipa::path(
    patch,
    path = "/service-versions/{serviceVersionId}",
    operation_id = "updateServiceVersion",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    request_body = VersionUpdateBody,
    responses(
        (status = 200, description = "Updated", body = VersionView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 412, description = "Precondition failed"),
        (status = 422, description = "Unprocessable"),
        (status = 428, description = "Precondition required"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn update_version(
    versions: &Versions,
    events: &StageEvents,
    context: &AuthContext,
    id: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: VersionUpdateBody = parse(headers, body)?;
    let patch = VersionPatch {
        release_notes: input.release_notes,
        tags: input.tags,
        archived: input.archived,
    };
    let version = versions
        .update(context, id, if_match(headers), patch)
        .await
        .map_err(problem)?;
    with_etag(events, context, StatusCode::OK, &version).await
}

/// `GET /services/{serviceId}/versions`: sorted by creation time or by the version order; paged.
#[utoipa::path(
    get,
    path = "/services/{serviceId}/versions",
    operation_id = "listServiceVersions",
    params(("serviceId" = String, Path, description = "The service")),
    responses(
        (status = 200, description = "A page of versions", body = VersionPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_versions(
    versions: &Versions,
    events: &StageEvents,
    context: &AuthContext,
    service: &str,
    uri: &Uri,
) -> Result<Json<VersionPage>, ApiError> {
    let parsed = VERSION_QUERY.parse(uri)?;
    let sort = format!(
        "{}{}",
        if parsed.sort.descending { "-" } else { "" },
        parsed.sort.field
    );
    let field = if parsed.sort.field == "version" {
        VersionSort::Version
    } else {
        VersionSort::CreatedAt
    };
    let include_archived = match parsed.filter_value("includeArchived") {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => {
            return Err(ApiError::validation(vec![FieldError::new(
                "#/query/includeArchived",
                "must be true or false",
            )]));
        }
    };
    // A cursor is [sort, key, id] and only fits the sort it was made for.
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([made_for, key, id]) if *made_for == sort => Some((key.clone(), id.clone())),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let query = VersionQuery {
        include_archived,
        tags: parsed
            .filter_values("tag")
            .into_iter()
            .map(str::to_owned)
            .collect(),
        sort: field,
        descending: parsed.sort.descending,
        limit: parsed.limit,
        after,
    };
    let rows = versions
        .list(context, service, query)
        .await
        .map_err(query_problem)?;
    let page = Page::from_rows(rows, parsed.limit, |v| {
        Cursor::new(vec![sort.clone(), v.sort_key(field), v.id.clone()])
    });
    let items = views(events, context, &page.items).await?;
    Ok(Json(VersionPage {
        items,
        next_cursor: page.next_cursor,
    }))
}
