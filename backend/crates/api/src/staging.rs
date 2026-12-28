//! The staging board (task T4.4): `getStagingBoard`. The handler translates
//! HTTP; the rules for "newest released" and "next planned" live in the
//! application's [`StagingBoard`] use case.

use std::{sync::Arc, time::SystemTime};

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
use tracersaurus_domain::{Role, parse_rfc3339, rfc3339, truncate_to_micros, unix_micros};
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, QuerySpec, Secured,
    stages::{StageView, view as stage_view},
};

const READ: &[Role] = &[Role::Viewer, Role::User];

const BOARD_QUERY: QuerySpec = QuerySpec {
    sorts: &["name"],
    default_sort: "name",
    filters: &[("includeArchived", false), ("asOf", false)],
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
    /// The requested time. Absent on the current board.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = crate::services::a_string)]
    as_of: Option<String>,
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
            .map(|(name, id)| cursor_after(name, id, board.as_of).encode()),
        as_of: board.as_of.map(rfc3339),
    }
}

/// The cursor after a row. On a past board it also carries the time, because a
/// page of one time says nothing about another.
fn cursor_after(name: &str, id: &str, as_of: Option<SystemTime>) -> Cursor {
    let mut values = vec![name.to_owned(), id.to_owned()];
    // Microseconds, shorter than the text form: a cursor has a length limit.
    values.extend(as_of.map(|at| unix_micros(at).to_string()));
    Cursor::new(values)
}

/// Where the page starts, from a cursor made for the same `asOf`.
fn start_after(
    cursor: Option<&Cursor>,
    as_of: Option<SystemTime>,
) -> Result<Option<(String, String)>, ApiError> {
    let Some(values) = cursor.map(Cursor::values) else {
        return Ok(None);
    };
    match (values, as_of) {
        ([name, id], None) => Ok(Some((name.clone(), id.clone()))),
        ([name, id, time], Some(at)) if *time == unix_micros(at).to_string() => {
            Ok(Some((name.clone(), id.clone())))
        }
        _ => Err(ApiError::invalid_cursor()),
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
    let as_of = match parsed.filter_value("asOf") {
        None => None,
        Some(text) => Some(parse_rfc3339(text).map(truncate_to_micros).ok_or_else(|| {
            ApiError::validation(vec![FieldError::new(
                "#/query/asOf".to_owned(),
                tracersaurus_domain::NOT_A_TIME,
            )])
        })?),
    };
    let after = start_after(parsed.cursor.as_ref(), as_of)?;
    let answer = board
        .get(
            context,
            project,
            BoardQuery {
                include_archived,
                limit: parsed.limit,
                after,
                as_of,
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
