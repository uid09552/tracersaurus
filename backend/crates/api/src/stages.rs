//! The stage operations (task T3.1): `listStages`, `createStage`,
//! `updateStage` and `reorderStages`. Handlers only translate HTTP; the rules
//! live in the application's [`Stages`] use case and its repository.

use std::sync::Arc;

use axum::{
    Extension, Json,
    body::Bytes,
    extract::Path,
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize};
use tracersaurus_application::{
    auth::AuthContext,
    stages::{StageChange, StageError, StageItem, Stages},
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{
    ApiError, FieldError, QuerySpec, Secured,
    projects::{Audit, audit_of},
};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

const STAGE_QUERY: QuerySpec = QuerySpec {
    sorts: &["position"],
    default_sort: "position",
    filters: &[("includeArchived", false)],
};

/// The four stage routes, wired to `stages`.
pub fn routes(stages: Arc<Stages>) -> Secured {
    let (for_list, for_create, for_update, for_order) =
        (stages.clone(), stages.clone(), stages.clone(), stages);
    Secured::new()
        .route(
            MethodFilter::GET,
            "/projects/{projectId}/stages",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(project): Path<String>, uri: Uri| {
                let stages = for_list.clone();
                async move { list_stages(&stages, &context, &project, &uri).await }
            },
        )
        .route(
            MethodFilter::POST,
            "/projects/{projectId}/stages",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(project): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let stages = for_create.clone();
                async move { create_stage(&stages, &context, &project, &headers, &body).await }
            },
        )
        .route(
            MethodFilter::PATCH,
            "/projects/{projectId}/stages/{stageId}",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path((project, stage)): Path<(String, String)>,
                  headers: HeaderMap,
                  body: Bytes| {
                let stages = for_update.clone();
                async move { update_stage(&stages, &context, &project, &stage, &headers, &body).await }
            },
        )
        .route(
            MethodFilter::PUT,
            "/projects/{projectId}/stage-order",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(project): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let stages = for_order.clone();
                async move { reorder_stages(&stages, &context, &project, &headers, &body).await }
            },
        )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StageView {
    id: String,
    project_id: String,
    name: String,
    position: i32,
    release_of_record: bool,
    archived: bool,
    audit: Audit,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct StageList {
    items: Vec<StageView>,
}

pub(crate) fn view(stage: &StageItem) -> StageView {
    StageView {
        id: stage.id.clone(),
        project_id: stage.project_id.clone(),
        name: stage.name.clone(),
        position: stage.position,
        release_of_record: stage.release_of_record,
        archived: stage.archived,
        audit: audit_of(stage.created_at, &stage.created_by, stage.updated_at),
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StageCreate {
    #[serde(default)]
    name: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StageUpdate {
    #[schema(nullable = false)]
    name: Option<String>,
    #[schema(nullable = false)]
    archived: Option<bool>,
    #[schema(nullable = false)]
    release_of_record: Option<bool>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StageOrder {
    #[serde(default)]
    stage_ids: Vec<String>,
}

fn problem(error: StageError) -> ApiError {
    match error {
        StageError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        StageError::NotFound => ApiError::not_found(),
        StageError::Conflict(detail) => ApiError::conflict(detail),
        StageError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

fn list_of(stages: &[StageItem]) -> Json<StageList> {
    Json(StageList {
        items: stages.iter().map(view).collect(),
    })
}

/// `GET /projects/{projectId}/stages`: the stages in order.
#[utoipa::path(
    get,
    path = "/projects/{projectId}/stages",
    operation_id = "listStages",
    params(("projectId" = String, Path, description = "The project")),
    responses(
        (status = 200, description = "All stages, ordered", body = StageList),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_stages(
    stages: &Stages,
    context: &AuthContext,
    project: &str,
    uri: &Uri,
) -> Result<Json<StageList>, ApiError> {
    let query = STAGE_QUERY.parse(uri)?;
    let include_archived = match query.filter_value("includeArchived") {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => {
            return Err(ApiError::validation(vec![FieldError::new(
                "#/query/includeArchived",
                "must be true or false",
            )]));
        }
    };
    let found = stages
        .list(context, project, include_archived)
        .await
        .map_err(problem)?;
    Ok(list_of(&found))
}

/// `POST /projects/{projectId}/stages`: add a stage at the end.
#[utoipa::path(
    post,
    path = "/projects/{projectId}/stages",
    operation_id = "createStage",
    params(("projectId" = String, Path, description = "The project")),
    request_body = StageCreate,
    responses(
        (status = 201, description = "Created", body = StageView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn create_stage(
    stages: &Stages,
    context: &AuthContext,
    project: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: StageCreate = crate::projects::parse(headers, body)?;
    let stage = stages
        .create(context, project, &input.name)
        .await
        .map_err(problem)?;
    let mut response = (StatusCode::CREATED, Json(view(&stage))).into_response();
    let location = format!("/api/v1/projects/{}/stages/{}", stage.project_id, stage.id);
    if let Ok(value) = HeaderValue::from_str(&location) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    Ok(response)
}

/// `PATCH /projects/{projectId}/stages/{stageId}`: rename, archive, or move the flag.
#[utoipa::path(
    patch,
    path = "/projects/{projectId}/stages/{stageId}",
    operation_id = "updateStage",
    params(
        ("projectId" = String, Path, description = "The project"),
        ("stageId" = String, Path, description = "The stage"),
    ),
    request_body = StageUpdate,
    responses(
        (status = 200, description = "Updated", body = StageView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn update_stage(
    stages: &Stages,
    context: &AuthContext,
    project: &str,
    stage: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Json<StageView>, ApiError> {
    let input: StageUpdate = crate::projects::parse(headers, body)?;
    let change = StageChange {
        name: input.name,
        archived: input.archived,
        release_of_record: input.release_of_record,
    };
    let updated = stages
        .update(context, project, stage, change)
        .await
        .map_err(problem)?;
    Ok(Json(view(&updated)))
}

/// `PUT /projects/{projectId}/stage-order`: set the order of all active stages.
#[utoipa::path(
    put,
    path = "/projects/{projectId}/stage-order",
    operation_id = "reorderStages",
    params(("projectId" = String, Path, description = "The project")),
    request_body = StageOrder,
    responses(
        (status = 200, description = "The stages in the new order", body = StageList),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn reorder_stages(
    stages: &Stages,
    context: &AuthContext,
    project: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Json<StageList>, ApiError> {
    let input: StageOrder = crate::projects::parse(headers, body)?;
    let ordered = stages
        .reorder(context, project, input.stage_ids)
        .await
        .map_err(problem)?;
    Ok(list_of(&ordered))
}
