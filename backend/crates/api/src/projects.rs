//! The project operations (task T2.1): `createProject`, `getProject` and
//! `updateProject` and `deleteProject`. Handlers only translate HTTP; the rules live in the
//! application's [`Projects`] use case.
//!
//! The body is read as bytes and checked inside the handler, not by an
//! extractor, so the order the contract promises holds: sign-in and role, then
//! the project (404), then `If-Match` (428, 400, 412), then the body (422).

use std::{sync::Arc, time::SystemTime};

use axum::{
    Extension, Json,
    body::Bytes,
    http::Uri,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize};
use tracersaurus_application::{
    auth::AuthContext,
    projects::{
        LabelUsage, NewProject, Project, ProjectError, ProjectPatch, ProjectQuery, Projects,
        SortField,
    },
};
use tracersaurus_domain::{Role, rfc3339};
use utoipa::ToSchema;

use crate::{ApiError, Cursor, FieldError, Page, QuerySpec, Secured, nul};

const PROJECT_QUERY: QuerySpec = QuerySpec {
    sorts: &["name", "createdAt"],
    default_sort: "name",
    filters: &[
        ("q", false),
        ("name", false),
        ("label", true),
        ("archived", false),
    ],
};

const LABEL_QUERY: QuerySpec = QuerySpec {
    sorts: &["label"],
    default_sort: "label",
    filters: &[("q", false)],
};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// The project routes, wired to `projects`.
pub fn routes(projects: Arc<Projects>) -> Secured {
    let (for_create, for_get, for_update) = (projects.clone(), projects.clone(), projects.clone());
    let for_delete = projects.clone();
    let (for_list, for_labels) = (projects.clone(), projects);
    Secured::new()
        .route(
            MethodFilter::GET,
            "/projects",
            READ,
            move |Extension(context): Extension<AuthContext>, uri: Uri| {
                let projects = for_list.clone();
                async move { list_projects(&projects, &context, &uri).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/labels",
            READ,
            move |Extension(context): Extension<AuthContext>, uri: Uri| {
                let projects = for_labels.clone();
                async move { list_labels(&projects, &context, &uri).await }
            },
        )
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
        .route(
            MethodFilter::DELETE,
            "/projects/{projectId}",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  axum::extract::Path(id): axum::extract::Path<String>,
                  headers: HeaderMap| {
                let projects = for_delete.clone();
                async move { delete_project(&projects, &context, &id, &headers).await }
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

pub(crate) fn time(at: SystemTime) -> String {
    rfc3339(at)
}

/// Who did it, as the API shows it.
pub(crate) fn actor_of(actor: &tracersaurus_application::projects::Actor) -> Actor {
    Actor {
        kind: actor.kind.as_str(),
        id: actor.id.clone(),
        display_name: actor.display_name.clone(),
    }
}

/// The audit block of any resource: who made it and when, and the last update.
pub(crate) fn audit_of(
    created_at: SystemTime,
    created_by: &tracersaurus_application::projects::Actor,
    updated_at: Option<SystemTime>,
) -> Audit {
    Audit {
        created_at: time(created_at),
        created_by: Actor {
            kind: created_by.kind.as_str(),
            id: created_by.id.clone(),
            display_name: created_by.display_name.clone(),
        },
        updated_at: updated_at.map(time),
    }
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
        ProjectError::NotArchived => ApiError::conflict("only an archived project can be deleted"),
        ProjectError::DependedOn => {
            ApiError::conflict("another project depends on a version of this project")
        }
        ProjectError::PreconditionRequired => ApiError::precondition_required(),
        ProjectError::BadIfMatch => ApiError::bad_request(
            "If-Match must be one strong, quoted ETag; * and W/ are not accepted",
        ),
        ProjectError::PreconditionFailed => ApiError::precondition_failed(),
        ProjectError::BadCursor => ApiError::invalid_cursor(),
        ProjectError::QuotaExceeded(exceeded) => ApiError::quota_exceeded(exceeded),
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
pub(crate) fn parse<T: serde::de::DeserializeOwned>(
    headers: &HeaderMap,
    body: &[u8],
) -> Result<T, ApiError> {
    if !is_json(headers) {
        return Err(
            ApiError::unsupported_media_type().with_allowed(vec!["application/json".to_owned()])
        );
    }
    if let Some(error) = nul::in_body(body) {
        return Err(ApiError::unprocessable(vec![error]));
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

/// `DELETE /projects/{projectId}`: for good, only when archived (ADR 0022).
#[utoipa::path(
    delete,
    path = "/projects/{projectId}",
    operation_id = "deleteProject",
    params(("projectId" = String, Path)),
    responses(
        (status = 204, description = "Deleted"),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Not archived, or another project depends on it"),
        (status = 412, description = "Precondition failed"),
        (status = 428, description = "Precondition required"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn delete_project(
    projects: &Projects,
    context: &AuthContext,
    id: &str,
    headers: &HeaderMap,
) -> Result<StatusCode, ApiError> {
    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok());
    projects
        .delete(context, id, if_match)
        .await
        .map_err(problem)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ProjectPage {
    items: Vec<ProjectView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct LabelUsageView {
    label: String,
    count: u64,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct LabelPage {
    items: Vec<LabelUsageView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

/// A bad filter is the client's query (400), not a body that broke a rule.
fn query_problem(error: ProjectError) -> ApiError {
    match error {
        ProjectError::Invalid(problems) => ApiError::validation(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        other => problem(other),
    }
}

fn sort_text(sort: crate::Sort) -> String {
    format!("{}{}", if sort.descending { "-" } else { "" }, sort.field)
}

/// `GET /projects`: search by name, exact name and labels; sorted and paged.
#[utoipa::path(
    get,
    path = "/projects",
    operation_id = "listProjects",
    responses(
        (status = 200, description = "A page of projects", body = ProjectPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_projects(
    projects: &Projects,
    context: &AuthContext,
    uri: &Uri,
) -> Result<Json<ProjectPage>, ApiError> {
    let parsed = PROJECT_QUERY.parse(uri)?;
    let sort = sort_text(parsed.sort);
    let field = if parsed.sort.field == "createdAt" {
        SortField::CreatedAt
    } else {
        SortField::Name
    };
    // A cursor is [sort, key, id] and only fits the sort it was made for.
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([made_for, key, id]) if *made_for == sort => Some((key.clone(), id.clone())),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let query = ProjectQuery {
        q: parsed.filter_value("q").map(str::to_owned),
        name: parsed.filter_value("name").map(str::to_owned),
        labels: parsed
            .filter_values("label")
            .into_iter()
            .map(str::to_owned)
            .collect(),
        sort: field,
        descending: parsed.sort.descending,
        limit: parsed.limit,
        after,
        archived: match parsed.filter_value("archived") {
            None | Some("false") => false,
            Some("true") => true,
            Some(_) => {
                return Err(ApiError::validation(vec![FieldError::new(
                    "#/query/archived".to_owned(),
                    "true or false".to_owned(),
                )]));
            }
        },
    };
    let rows = projects.list(context, query).await.map_err(query_problem)?;
    let page = Page::from_rows(rows, parsed.limit, |p| {
        Cursor::new(vec![sort.clone(), p.sort_key(field), p.id.clone()])
    });
    Ok(Json(ProjectPage {
        items: page.items.iter().map(view).collect(),
        next_cursor: page.next_cursor,
    }))
}

/// `GET /labels`: labels in use on active projects, with their counts.
#[utoipa::path(
    get,
    path = "/labels",
    operation_id = "listLabels",
    responses(
        (status = 200, description = "A page of labels", body = LabelPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_labels(
    projects: &Projects,
    context: &AuthContext,
    uri: &Uri,
) -> Result<Json<LabelPage>, ApiError> {
    let parsed = LABEL_QUERY.parse(uri)?;
    let prefix = parsed.filter_value("q");
    if prefix.is_some_and(|q| q.chars().count() > 63) {
        return Err(ApiError::validation(vec![FieldError::new(
            "#/query/q",
            "at most 63 characters",
        )]));
    }
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([label]) => Some(label.as_str()),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let rows = projects
        .labels(context, prefix, parsed.limit, after)
        .await
        .map_err(query_problem)?;
    let page = Page::from_rows(rows, parsed.limit, |l: &LabelUsage| {
        Cursor::new(vec![l.label.clone()])
    });
    Ok(Json(LabelPage {
        items: page
            .items
            .into_iter()
            .map(|l| LabelUsageView {
                label: l.label,
                count: l.count,
            })
            .collect(),
        next_cursor: page.next_cursor,
    }))
}
