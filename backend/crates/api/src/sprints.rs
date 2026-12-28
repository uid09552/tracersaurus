//! REST adapter for project sprint schedules.

use std::sync::Arc;

use axum::{
    Extension, Json,
    body::Bytes,
    extract::Path,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize};
use tracersaurus_application::{
    auth::AuthContext,
    sprints::{SprintChange, SprintError, SprintView, Sprints},
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{ApiError, FieldError, Secured, projects::parse};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

pub fn routes(sprints: Arc<Sprints>) -> Secured {
    let read = sprints.clone();
    Secured::new()
        .route(
            MethodFilter::GET,
            "/projects/{projectId}/sprint-schedule",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>| {
                let service = read.clone();
                async move { get_sprint_schedule(&service, &context, &id).await }
            },
        )
        .route(
            MethodFilter::PUT,
            "/projects/{projectId}/sprint-schedule",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(id): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let service = sprints.clone();
                async move { change_sprint_schedule(&service, &context, &id, &headers, &body).await }
            },
        )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SprintSegmentBody {
    start_date: String,
    start_number: u32,
    cycle_weeks: u32,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SprintScheduleBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    end_exclusive: Option<String>,
    segments: Vec<SprintSegmentBody>,
}

#[derive(Deserialize, ToSchema)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum SprintChangeBody {
    Create {
        start_date: String,
        start_number: i64,
        cycle_weeks: i64,
        months: i64,
    },
    Extend {
        end_exclusive: String,
    },
    Adjust {
        start_date: String,
        cycle_weeks: i64,
        months: i64,
    },
}

fn response(view: SprintView) -> Result<Response, ApiError> {
    let (end_exclusive, segments) = match view.schedule {
        Some(schedule) => (
            Some(schedule.end_exclusive().to_owned()),
            schedule
                .segments()
                .into_iter()
                .map(|s| SprintSegmentBody {
                    start_date: s.start_date,
                    start_number: s.start_number,
                    cycle_weeks: s.cycle_weeks,
                })
                .collect(),
        ),
        None => (None, Vec::new()),
    };
    let mut response = (
        StatusCode::OK,
        Json(SprintScheduleBody {
            end_exclusive,
            segments,
        }),
    )
        .into_response();
    let value = HeaderValue::from_str(&view.etag)
        .map_err(|_| ApiError::from_status(StatusCode::INTERNAL_SERVER_ERROR))?;
    response.headers_mut().insert(header::ETAG, value);
    Ok(response)
}

fn problem(error: SprintError) -> ApiError {
    use tracersaurus_domain::SprintError as Rule;
    match error {
        SprintError::NotFound => ApiError::not_found(),
        SprintError::Conflict => {
            ApiError::conflict("the project is archived or the action conflicts with the schedule")
        }
        SprintError::ProjectArchived => {
            ApiError::conflict(tracersaurus_application::read_only::ARCHIVED_PROJECT)
        }
        SprintError::PreconditionRequired => ApiError::precondition_required(),
        SprintError::BadIfMatch => {
            ApiError::bad_request("If-Match must be one strong, quoted ETag")
        }
        SprintError::PreconditionFailed => ApiError::precondition_failed(),
        SprintError::Invalid(rule) => {
            let (field, message) = match rule {
                Rule::InvalidDate => ("startDate", "must be a valid calendar date"),
                Rule::InvalidNumber => ("startNumber", "the sprint number is out of range"),
                Rule::InvalidCycle => ("cycleWeeks", "must be between 1 and 52"),
                Rule::InvalidMonths => ("months", "must be between 1 and 120"),
                Rule::InvalidHorizon => ("endExclusive", "the planning horizon is invalid"),
                Rule::InvalidBoundary => ("startDate", "must be a future sprint boundary"),
                Rule::TooManySegments => ("startDate", "at most 128 schedule segments are allowed"),
            };
            ApiError::unprocessable(vec![FieldError::new(format!("#/{field}"), message)])
        }
        SprintError::Unavailable => ApiError::from_status(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

#[utoipa::path(
    get, path = "/projects/{projectId}/sprint-schedule",
    operation_id = "getSprintSchedule",
    params(("projectId" = String, Path, description = "The project")),
    responses(
        (status = 200, description = "The sprint schedule", body = SprintScheduleBody),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
        (status = 500, description = "Internal error"),
    )
)]
async fn get_sprint_schedule(
    service: &Sprints,
    context: &AuthContext,
    id: &str,
) -> Result<Response, ApiError> {
    response(service.get(context, id).await.map_err(problem)?)
}

#[utoipa::path(
    put, path = "/projects/{projectId}/sprint-schedule",
    operation_id = "changeSprintSchedule",
    params(("projectId" = String, Path, description = "The project")),
    request_body = SprintChangeBody,
    responses(
        (status = 200, description = "Updated schedule", body = SprintScheduleBody),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 412, description = "Precondition failed"),
        (status = 422, description = "Unprocessable"),
        (status = 428, description = "Precondition required"),
        (status = 429, description = "Too many requests"),
        (status = 500, description = "Internal error"),
    )
)]
async fn change_sprint_schedule(
    service: &Sprints,
    context: &AuthContext,
    id: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let etag = headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok());
    let state = service.check(context, id, etag).await.map_err(problem)?;
    let body: SprintChangeBody = parse(headers, body)?;
    if matches!(
        (&state.schedule, &body),
        (Some(_), SprintChangeBody::Create { .. })
            | (
                None,
                SprintChangeBody::Extend { .. } | SprintChangeBody::Adjust { .. }
            )
    ) {
        return Err(problem(SprintError::Conflict));
    }
    let mut errors = Vec::new();
    let (date_field, date) = match &body {
        SprintChangeBody::Create { start_date, .. }
        | SprintChangeBody::Adjust { start_date, .. } => ("startDate", start_date),
        SprintChangeBody::Extend { end_exclusive } => ("endExclusive", end_exclusive),
    };
    if !date.is_ascii() || !tracersaurus_domain::is_date(date) {
        errors.push(FieldError::new(
            format!("#/{date_field}"),
            "must be a valid calendar date",
        ));
    }
    let mut number = |name: &str, value: i64, maximum: i64| {
        if !(1..=maximum).contains(&value) {
            errors.push(FieldError::new(
                format!("#/{name}"),
                format!("must be between 1 and {maximum}"),
            ));
        }
    };
    match &body {
        SprintChangeBody::Create {
            start_number,
            cycle_weeks,
            months,
            ..
        } => {
            number("startNumber", *start_number, 1_000_000);
            number("cycleWeeks", *cycle_weeks, 52);
            number("months", *months, 120);
        }
        SprintChangeBody::Adjust {
            cycle_weeks,
            months,
            ..
        } => {
            number("cycleWeeks", *cycle_weeks, 52);
            number("months", *months, 120);
        }
        SprintChangeBody::Extend { .. } => {}
    }
    if !errors.is_empty() {
        return Err(ApiError::unprocessable(errors));
    }
    let convert = |value: i64| {
        u32::try_from(value).map_err(|_| ApiError::from_status(StatusCode::INTERNAL_SERVER_ERROR))
    };
    let change = match body {
        SprintChangeBody::Create {
            start_date,
            start_number,
            cycle_weeks,
            months,
        } => SprintChange::Create {
            start_date,
            start_number: convert(start_number)?,
            cycle_weeks: convert(cycle_weeks)?,
            months: convert(months)?,
        },
        SprintChangeBody::Extend { end_exclusive } => SprintChange::Extend { end_exclusive },
        SprintChangeBody::Adjust {
            start_date,
            cycle_weeks,
            months,
        } => SprintChange::Adjust {
            start_date,
            cycle_weeks: convert(cycle_weeks)?,
            months: convert(months)?,
        },
    };
    response(
        service
            .change(context, id, etag, change)
            .await
            .map_err(problem)?,
    )
}
