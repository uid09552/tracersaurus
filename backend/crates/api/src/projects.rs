//! The project operations (task T2.1): `createProject`, `getProject` and
//! `updateProject`. Handlers only translate HTTP; the rules live in the
//! application's [`Projects`] use case.
//!
//! The body is read as bytes and checked inside the handler, not by an
//! extractor, so the order the contract promises holds: sign-in and role, then
//! the project (404), then `If-Match` (428, 400, 412), then the body (422).

use std::{sync::Arc, time::SystemTime};

use axum::{
    Extension, Json,
    body::Bytes,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize};
use tracersaurus_application::{
    auth::AuthContext,
    projects::{NewProject, Project, ProjectError, ProjectPatch, Projects},
};
use tracersaurus_domain::{Role, rfc3339};
use utoipa::ToSchema;

use crate::{ApiError, FieldError, Secured};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// The three project routes, wired to `projects`.
pub fn routes(projects: Arc<Projects>) -> Secured {
    let (for_create, for_get, for_update) = (projects.clone(), projects.clone(), projects);
    Secured::new()
        .route(
            MethodFilter::POST,
            "/projects",
            WRITE,
            move |Extension(context): Extension<AuthContext>, headers: HeaderMap, body: Bytes| {
                let projects = for_create.clone();
                async move { create_project(&projects, &context, &headers, &body).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/projects/{projectId}",
            READ,
            move |Extension(context): Extension<AuthContext>,
                  axum::extract::Path(id): axum::extract::Path<String>| {
                let projects = for_get.clone();
                async move { get_project(&projects, &context, &id).await }
            },
        )
        .route(
            MethodFilter::PATCH,
            "/projects/{projectId}",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  axum::extract::Path(id): axum::extract::Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let projects = for_update.clone();
                async move { update_project(&projects, &context, &id, &headers, &body).await }
            },
        )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Actor {
    kind: &'static str,
    id: String,
    display_name: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Audit {
    created_at: String,
    created_by: Actor,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    updated_at: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectView {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    description: Option<String>,
    labels: Vec<String>,
    archived: bool,
    audit: Audit,
}

fn time(at: SystemTime) -> String {
    rfc3339(at)
}

fn view(project: &Project) -> ProjectView {
    ProjectView {
        id: project.id.clone(),
        name: project.name.clone(),
        description: project.description.clone(),
        labels: project.labels.clone(),
        archived: project.archived,
        audit: Audit {
            created_at: time(project.created_at),
            created_by: Actor {
                kind: project.created_by.kind.as_str(),
                id: project.created_by.id.clone(),
                display_name: project.created_by.display_name.clone(),
            },
            updated_at: project.updated_at.map(time),
        },
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ProjectCreate {
    #[serde(default)]
    name: String,
    #[schema(nullable = false)]
    description: Option<String>,
    #[serde(default)]
    labels: Vec<String>,
    #[schema(nullable = false)]
    stages: Option<Vec<String>>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ProjectUpdate {
    #[schema(nullable = false)]
    name: Option<String>,
    #[schema(nullable = false)]
    description: Option<String>,
    #[schema(nullable = false)]
    labels: Option<Vec<String>>,
    #[schema(nullable = false)]
    archived: Option<bool>,
}

fn problem(error: ProjectError) -> ApiError {
    match error {
        ProjectError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        ProjectError::NotFound => ApiError::not_found(),
        ProjectError::Conflict => ApiError::conflict("a project with this name already exists"),
        ProjectError::PreconditionRequired => ApiError::precondition_required(),
        ProjectError::BadIfMatch => ApiError::bad_request(
            "If-Match must be one strong, quoted ETag; * and W/ are not accepted",
        ),
        ProjectError::PreconditionFailed => ApiError::precondition_failed(),
        ProjectError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|media| media.trim().to_ascii_lowercase())
        .is_some_and(|media| media == "application/json" || media.ends_with("+json"))
}

/// 415 for a wrong media type, 400 for text that is not JSON, 422 for JSON
/// that is not the shape the operation takes (unknown or mistyped field).
fn parse<T: serde::de::DeserializeOwned>(headers: &HeaderMap, body: &[u8]) -> Result<T, ApiError> {
    if !is_json(headers) {
        return Err(
            ApiError::unsupported_media_type().with_allowed(vec!["application/json".to_owned()])
        );
    }
    serde_json::from_slice(body).map_err(|error| {
        if error.is_data() {
            let message = error.to_string();
            let message = message
                .split(" at line ")
                .next()
                .unwrap_or(&message)
                .to_owned();
            // `unknown field \`owner\`, expected ...` names the field; other
            // shape errors name the field in the message only.
            let pointer = message
                .strip_prefix("unknown field `")
                .and_then(|rest| rest.split('`').next())
                .map(|field| format!("/{}", field.replace('~', "~0").replace('/', "~1")))
                .unwrap_or_default();
            ApiError::unprocessable(vec![FieldError::new(pointer, message)])
        } else {
            ApiError::bad_request("the body is not valid JSON")
        }
    })
}

fn with_etag(status: StatusCode, project: &Project) -> Response {
    let mut response = (status, Json(view(project))).into_response();
    if let Ok(value) = HeaderValue::from_str(&project.etag()) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

/// `POST /projects`: create a project and its stages.
#[utoipa::path(
    post,
    path = "/projects",
    operation_id = "createProject",
    request_body = ProjectCreate,
    responses(
        (status = 201, description = "Created", body = ProjectView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn create_project(
    projects: &Projects,
    context: &AuthContext,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: ProjectCreate = parse(headers, body)?;
    let created = projects
        .create(
            context,
            NewProject {
                name: input.name,
                description: input.description,
                labels: input.labels,
                stages: input.stages,
            },
        )
        .await
        .map_err(problem)?;
    let mut response = with_etag(StatusCode::CREATED, &created.project);
    if let Ok(value) = HeaderValue::from_str(&format!("/api/v1/projects/{}", created.project.id)) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    Ok(response)
}

/// `GET /projects/{projectId}`.
#[utoipa::path(
    get,
    path = "/projects/{projectId}",
    operation_id = "getProject",
    params(("projectId" = String, Path, description = "The project")),
    responses(
        (status = 200, description = "The project", body = ProjectView),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_project(
    projects: &Projects,
    context: &AuthContext,
    id: &str,
) -> Result<Response, ApiError> {
    let project = projects.get(context, id).await.map_err(problem)?;
    Ok(with_etag(StatusCode::OK, &project))
}

/// `PATCH /projects/{projectId}`: rename, relabel or archive.
#[utoipa::path(
    patch,
    path = "/projects/{projectId}",
    operation_id = "updateProject",
    params(("projectId" = String, Path, description = "The project")),
    request_body = ProjectUpdate,
    responses(
        (status = 200, description = "Updated", body = ProjectView),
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
async fn update_project(
    projects: &Projects,
    context: &AuthContext,
    id: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: ProjectUpdate = parse(headers, body)?;
    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok());
    let patch = ProjectPatch {
        name: input.name,
        description: input.description,
        labels: input.labels,
        archived: input.archived,
    };
    let project = projects
        .update(context, id, if_match, patch)
        .await
        .map_err(problem)?;
    Ok(with_etag(StatusCode::OK, &project))
}
