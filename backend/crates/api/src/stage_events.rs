//! The stage event operations (task T4.2): `listStageEvents` and
//! `recordStageEvent`. Handlers only translate HTTP; the rules live in the
//! application's [`StageEvents`] use case. `Idempotency-Key` is read here and
//! checked there.

use std::sync::Arc;

use axum::{
    Extension, Json,
    body::Bytes,
    extract::Path,
    http::{HeaderMap, StatusCode, Uri},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize};
use tracersaurus_application::{
    auth::AuthContext,
    stage_events::{NewStageEvent, StageEventError, StageEventItem, StageEvents},
};
use tracersaurus_domain::{EventKind, Role};
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, Page, QuerySpec, Secured,
    projects::{Actor, actor_of, parse, time},
    services::a_string,
};

const EVENT_QUERY: QuerySpec = QuerySpec {
    sorts: &["recordedAt"],
    default_sort: "recordedAt",
    filters: &[("stageId", false)],
};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// The two stage event routes, wired to `events`.
pub fn routes(events: Arc<StageEvents>) -> Secured {
    let (for_list, for_record) = (events.clone(), events);
    Secured::new()
        .route(
            MethodFilter::GET,
            "/service-versions/{serviceVersionId}/stage-events",
            READ,
            move |Extension(context): Extension<AuthContext>,
                  Path(version): Path<String>,
                  uri: Uri| {
                let events = for_list.clone();
                async move { list_events(&events, &context, &version, &uri).await }
            },
        )
        .route(
            MethodFilter::POST,
            "/service-versions/{serviceVersionId}/stage-events",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(version): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let events = for_record.clone();
                async move { record_event(&events, &context, &version, &headers, &body).await }
            },
        )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StageEventView {
    id: String,
    service_version_id: String,
    stage_id: String,
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    planned_date: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    actual_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = a_string)]
    requirement_at_event: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    supersedes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    superseded_by: Option<String>,
    source: String,
    recorded_at: String,
    recorded_by: Actor,
}

fn view(event: &StageEventItem) -> StageEventView {
    StageEventView {
        id: event.id.clone(),
        service_version_id: event.service_version_id.clone(),
        stage_id: event.stage_id.clone(),
        kind: event.kind.as_str().to_owned(),
        planned_date: event.planned_date.clone(),
        actual_at: event.actual_at.map(time),
        reason: event.reason.clone(),
        requirement_at_event: event.requirement_at_event.map(|r| r.as_str().to_owned()),
        supersedes: event.supersedes.clone(),
        superseded_by: event.superseded_by.clone(),
        source: event.source.as_str().to_owned(),
        recorded_at: time(event.recorded_at),
        recorded_by: actor_of(&event.recorded_by),
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StageEventCreate {
    stage_id: String,
    kind: String,
    #[schema(nullable = false)]
    planned_date: Option<String>,
    #[schema(nullable = false)]
    actual_at: Option<String>,
    #[schema(nullable = false)]
    reason: Option<String>,
    #[schema(nullable = false)]
    supersedes: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct StageEventPage {
    items: Vec<StageEventView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

fn problem(error: StageEventError) -> ApiError {
    match error {
        StageEventError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        StageEventError::NotFound => ApiError::not_found(),
        StageEventError::BadKey => ApiError::bad_request(
            "the Idempotency-Key header is required and must be 8 to 128 characters",
        ),
        StageEventError::Conflict(detail) => ApiError::conflict(detail),
        StageEventError::BadCursor => ApiError::invalid_cursor(),
        StageEventError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// A bad filter is the client's query (400), not a body that broke a rule.
fn query_problem(error: StageEventError) -> ApiError {
    match error {
        StageEventError::Invalid(problems) => ApiError::validation(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        other => problem(other),
    }
}

/// `POST /service-versions/{serviceVersionId}/stage-events`.
#[utoipa::path(
    post,
    path = "/service-versions/{serviceVersionId}/stage-events",
    operation_id = "recordStageEvent",
    params(
        ("serviceVersionId" = String, Path, description = "The service version"),
        ("Idempotency-Key" = String, Header, description = "8 to 128 characters; the same key and body returns the first result"),
    ),
    request_body = StageEventCreate,
    responses(
        (status = 200, description = "Replay of an earlier identical request", body = StageEventView),
        (status = 201, description = "Recorded", body = StageEventView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn record_event(
    events: &StageEvents,
    context: &AuthContext,
    version: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: StageEventCreate = parse(headers, body)?;
    let key = headers
        .get("idempotency-key")
        .and_then(|value| value.to_str().ok());
    let kind = EventKind::parse(&input.kind).ok_or_else(|| {
        ApiError::unprocessable(vec![FieldError::new(
            "/kind",
            "must be planned, released, skipped or rolledBack",
        )])
    })?;
    let recorded = events
        .record(
            context,
            version,
            key,
            NewStageEvent {
                stage_id: input.stage_id,
                kind,
                planned_date: input.planned_date,
                actual_at: input.actual_at,
                reason: input.reason,
                supersedes: input.supersedes,
            },
        )
        .await
        .map_err(problem)?;
    let status = if recorded.replayed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(view(&recorded.event))).into_response())
}

/// `GET /service-versions/{serviceVersionId}/stage-events`: oldest first; paged.
#[utoipa::path(
    get,
    path = "/service-versions/{serviceVersionId}/stage-events",
    operation_id = "listStageEvents",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    responses(
        (status = 200, description = "Events, oldest first", body = StageEventPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_events(
    events: &StageEvents,
    context: &AuthContext,
    version: &str,
    uri: &Uri,
) -> Result<Json<StageEventPage>, ApiError> {
    let parsed = EVENT_QUERY.parse(uri)?;
    if parsed.sort.descending {
        return Err(ApiError::validation(vec![FieldError::new(
            "#/query/sort",
            "events come oldest first only",
        )]));
    }
    let stage = parsed.filter_value("stageId").map(str::to_owned);
    // A cursor is [stage filter, recorded micros, id] and only fits the filter it was made for.
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([made_for, key, id]) if Some(made_for.as_str()) == stage.as_deref().or(Some("")) => {
            Some((key.clone(), id.clone()))
        }
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let rows = events
        .list(context, version, stage.as_deref(), after, parsed.limit)
        .await
        .map_err(query_problem)?;
    let filter = stage.unwrap_or_default();
    let page = Page::from_rows(rows, parsed.limit, |e| {
        Cursor::new(vec![filter.clone(), e.sort_key(), e.id.clone()])
    });
    Ok(Json(StageEventPage {
        items: page.items.iter().map(view).collect(),
        next_cursor: page.next_cursor,
    }))
}
