//! The staging board (task T4.4): `getStagingBoard`. The handler translates
//! HTTP; the rules for "newest released" and "next planned" live in the
//! application's [`StagingBoard`] use case.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::Path,
    http::{StatusCode, Uri},
    routing::MethodFilter,
};
use serde::Serialize;
use tracersaurus_application::{
    auth::AuthContext,
    staging_board::{Board, BoardCell, BoardError, BoardQuery, StagingBoard},
};
use tracersaurus_domain::{Role, rfc3339};
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, QuerySpec, Secured,
    stages::{StageView, view as stage_view},
};

const READ: &[Role] = &[Role::Viewer, Role::User];

const BOARD_QUERY: QuerySpec = QuerySpec {
    sorts: &["name"],
    default_sort: "name",
    filters: &[("includeArchived", false)],
};

/// The staging board route, wired to `board`.
pub fn routes(board: Arc<StagingBoard>) -> Secured {
    Secured::new().route(
        MethodFilter::GET,
        "/projects/{projectId}/staging",
        READ,
        move |Extension(context): Extension<AuthContext>, Path(project): Path<String>, uri: Uri| {
            let board = board.clone();
            async move { get_staging_board(&board, &context, &project, &uri).await }
        },
    )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleasedView {
    service_version_id: String,
    version: String,
    actual_at: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlannedView {
    service_version_id: String,
    version: String,
    planned_date: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CellView {
    stage_id: String,
    requirement: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    latest_released: Option<ReleasedView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_planned: Option<PlannedView>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RowView {
    service_id: String,
    service_name: String,
    cells: Vec<CellView>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StagingBoardView {
    project_id: String,
    stages: Vec<StageView>,
    rows: Vec<RowView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

fn cell_view(cell: &BoardCell) -> CellView {
    CellView {
        stage_id: cell.stage_id.clone(),
        requirement: cell.requirement.as_str(),
        latest_released: cell.latest_released.as_ref().map(|r| ReleasedView {
            service_version_id: r.service_version_id.clone(),
            version: r.version.clone(),
            actual_at: rfc3339(r.actual_at),
        }),
        next_planned: cell.next_planned.as_ref().map(|p| PlannedView {
            service_version_id: p.service_version_id.clone(),
            version: p.version.clone(),
            planned_date: p.planned_date.clone(),
        }),
    }
}

fn view(board: &Board) -> StagingBoardView {
    StagingBoardView {
        project_id: board.project_id.clone(),
        stages: board.stages.iter().map(stage_view).collect(),
        rows: board
            .rows
            .iter()
            .map(|row| RowView {
                service_id: row.service_id.clone(),
                service_name: row.service_name.clone(),
                cells: row.cells.iter().map(cell_view).collect(),
            })
            .collect(),
        next_cursor: board
            .next
            .as_ref()
            .map(|(name, id)| Cursor::new(vec![name.clone(), id.clone()]).encode()),
    }
}

/// `GET /projects/{projectId}/staging`.
#[utoipa::path(
    get,
    path = "/projects/{projectId}/staging",
    operation_id = "getStagingBoard",
    params(("projectId" = String, Path, description = "The project")),
    responses(
        (status = 200, description = "One row per service, one cell per stage", body = StagingBoardView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_staging_board(
    board: &StagingBoard,
    context: &AuthContext,
    project: &str,
    uri: &Uri,
) -> Result<Json<StagingBoardView>, ApiError> {
    let parsed = BOARD_QUERY.parse(uri)?;
    let include_archived = match parsed.filter_value("includeArchived") {
        None | Some("false") => false,
        Some("true") => true,
        Some(_) => {
            return Err(ApiError::validation(vec![FieldError::new(
                "#/query/includeArchived".to_owned(),
                "must be true or false".to_owned(),
            )]));
        }
    };
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([name, id]) => Some((name.clone(), id.clone())),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let answer = board
        .get(
            context,
            project,
            BoardQuery {
                include_archived,
                limit: parsed.limit,
                after,
                as_of: None,
            },
        )
        .await
        .map_err(|error| match error {
            BoardError::NotFound => ApiError::not_found(),
            BoardError::BadCursor => ApiError::invalid_cursor(),
            BoardError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
        })?;
    Ok(Json(view(&answer)))
}
