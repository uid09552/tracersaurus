//! The schedule (task T5.1): `getSchedule`. The handler translates HTTP; state,
//! lateness, ranges and ordering live in the application's [`Schedule`] use case.

use std::sync::Arc;

use axum::{
    Extension, Json,
    http::{StatusCode, Uri},
    routing::MethodFilter,
};
use serde::Serialize;
use tracersaurus_application::{
    auth::AuthContext,
    schedule::{Schedule, ScheduleError, ScheduleItem, ScheduleQuery, ScheduleSort},
};
use tracersaurus_domain::{Role, StageState, TenantId, is_date, rfc3339};
use utoipa::ToSchema;

use crate::{ApiError, Cursor, FieldError, ListQuery, QuerySpec, Secured};

const READ: &[Role] = &[Role::Viewer, Role::User];

const SCHEDULE_QUERY: QuerySpec = QuerySpec {
    sorts: &["date", "serviceName", "projectName", "stage", "version"],
    default_sort: "date",
    filters: &[
        ("from", false),
        ("to", false),
        ("projectId", false),
        ("serviceId", false),
        ("stageId", false),
        ("state", false),
        ("version", false),
        ("late", false),
        ("q", false),
        ("includeArchived", false),
    ],
};

/// The schedule route, wired to `schedule`.
pub fn routes(schedule: Arc<Schedule>) -> Secured {
    Secured::new().route(
        MethodFilter::GET,
        "/schedule",
        READ,
        move |Extension(context): Extension<AuthContext>, uri: Uri| {
            let schedule = schedule.clone();
            async move { get_schedule(&schedule, &context, &uri).await }
        },
    )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ScheduleEntryView {
    service_version_id: String,
    service_id: String,
    service_name: String,
    project_id: String,
    project_name: String,
    version: String,
    stage_id: String,
    stage_name: String,
    // Optional in the contract (api/openapi.yaml); always sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    release_of_record: Option<bool>,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    planned_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    actual_at: Option<String>,
    /// As on `StageStatus`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = crate::services::a_string)]
    rolled_back_at: Option<String>,
    late: bool,
    /// Only present with `includeArchived=true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    archived: Option<bool>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SchedulePageView {
    items: Vec<ScheduleEntryView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

fn entry(item: &ScheduleItem, with_archived: bool) -> ScheduleEntryView {
    ScheduleEntryView {
        service_version_id: item.service_version_id.clone(),
        service_id: item.service_id.clone(),
        service_name: item.service_name.clone(),
        project_id: item.project_id.clone(),
        project_name: item.project_name.clone(),
        version: item.version.clone(),
        stage_id: item.stage_id.clone(),
        stage_name: item.stage_name.clone(),
        release_of_record: Some(item.release_of_record),
        state: item.state.as_str(),
        planned_date: item.planned_date.clone(),
        actual_at: item.actual_at.map(rfc3339),
        rolled_back_at: item.rolled_back_at.map(rfc3339),
        late: item.late,
        archived: with_archived.then_some(item.archived),
    }
}

fn bad(name: &str, message: &str) -> FieldError {
    FieldError::new(format!("#/query/{name}"), message.to_owned())
}

/// The query as the application wants it, or every problem found.
fn parse(uri: &Uri) -> Result<ScheduleQuery, ApiError> {
    let parsed: ListQuery = SCHEDULE_QUERY.parse(uri)?;
    let mut errors = Vec::new();
    let mut date = |name: &str| -> String {
        match parsed.filter_value(name) {
            Some(text) if is_date(text) => text.to_owned(),
            Some(_) => {
                errors.push(bad(name, "must be a date, YYYY-MM-DD"));
                String::new()
            }
            None => {
                errors.push(bad(name, "is required"));
                String::new()
            }
        }
    };
    let (from, to) = (date("from"), date("to"));
    let mut id = |name: &str| -> Option<String> {
        parsed.filter_value(name).and_then(|text| {
            if TenantId::new(text).is_ok() {
                Some(text.to_owned())
            } else {
                errors.push(bad(name, "must be an ID"));
                None
            }
        })
    };
    let (project_id, service_id, stage_id) = (id("projectId"), id("serviceId"), id("stageId"));
    let state = parsed.filter_value("state").and_then(|text| {
        [
            StageState::NotPlanned,
            StageState::Planned,
            StageState::Released,
            StageState::Skipped,
        ]
        .into_iter()
        .find(|s| s.as_str() == text)
        .or_else(|| {
            errors.push(bad(
                "state",
                "must be notPlanned, planned, released or skipped",
            ));
            None
        })
    });
    let mut flag = |name: &str| -> Option<bool> {
        match parsed.filter_value(name) {
            None => None,
            Some("true") => Some(true),
            Some("false") => Some(false),
            Some(_) => {
                errors.push(bad(name, "must be true or false"));
                None
            }
        }
    };
    let (late, include_archived) = (flag("late"), flag("includeArchived").unwrap_or(false));
    let q = parsed.filter_value("q").map(str::to_owned);
    if let Some(text) = &q {
        let length = text.chars().count();
        if !(2..=100).contains(&length) {
            errors.push(bad("q", "must be 2 to 100 characters"));
        }
    }
    let version = parsed.filter_value("version").map(str::to_owned);
    if !errors.is_empty() {
        return Err(ApiError::validation(errors));
    }
    let sort = match parsed.sort.field {
        "serviceName" => ScheduleSort::ServiceName,
        "projectName" => ScheduleSort::ProjectName,
        "stage" => ScheduleSort::Stage,
        "version" => ScheduleSort::Version,
        _ => ScheduleSort::Date,
    };
    let after = parsed
        .cursor
        .as_ref()
        .map(|cursor| cursor.values().to_vec());
    Ok(ScheduleQuery {
        from,
        to,
        project_id,
        service_id,
        stage_id,
        state,
        version,
        late,
        q,
        include_archived,
        sort,
        descending: parsed.sort.descending,
        limit: parsed.limit,
        after,
    })
}

/// `GET /schedule`.
#[utoipa::path(
    get,
    path = "/schedule",
    operation_id = "getSchedule",
    params(
        ("from" = String, Query, description = "First day, YYYY-MM-DD"),
        ("to" = String, Query, description = "Last day, inclusive, at most 400 days after from"),
        ("projectId" = Option<String>, Query, description = "Only this project"),
        ("serviceId" = Option<String>, Query, description = "Only this service"),
        ("stageId" = Option<String>, Query, description = "Only this stage"),
        ("state" = Option<String>, Query, description = "Only this stage state"),
        ("version" = Option<String>, Query, description = "Exact version string"),
        ("late" = Option<bool>, Query, description = "Only late, or only not late"),
        ("q" = Option<String>, Query, description = "Literal substring of service, project, version or stage name"),
        ("includeArchived" = Option<bool>, Query, description = "Include archived versions"),
        ("sort" = Option<String>, Query, description = "date, serviceName, projectName, stage or version; a leading - reverses"),
        ("limit" = Option<u32>, Query, description = "Page size"),
        ("cursor" = Option<String>, Query, description = "From a previous page"),
    ),
    responses(
        (status = 200, description = "A page of schedule entries", body = SchedulePageView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_schedule(
    schedule: &Schedule,
    context: &AuthContext,
    uri: &Uri,
) -> Result<Json<SchedulePageView>, ApiError> {
    let query = parse(uri)?;
    let with_archived = query.include_archived;
    let page = schedule
        .get(context, query)
        .await
        .map_err(|error| match error {
            ScheduleError::Invalid(problems) => ApiError::unprocessable(
                problems
                    .into_iter()
                    .map(|p| FieldError::new(p.pointer, p.message))
                    .collect(),
            ),
            ScheduleError::BadCursor => ApiError::invalid_cursor(),
            ScheduleError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
        })?;
    Ok(Json(SchedulePageView {
        items: page.items.iter().map(|i| entry(i, with_archived)).collect(),
        next_cursor: page.next.map(|values| Cursor::new(values).encode()),
    }))
}
