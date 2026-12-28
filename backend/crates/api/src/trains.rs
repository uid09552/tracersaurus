//! The release train operations (tasks T4.9, T4.10, T5.4): trains, members,
//! milestones and the timeline. Handlers only translate HTTP; the rules live in
//! the application's [`Trains`] use case. Body and `If-Match` are checked in the
//! order the contract promises.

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
    stage_events::StageEvents,
    trains::{
        MemberOutcome, MilestoneItem, TimelineQuery, TrainError, TrainItem, TrainPatch, TrainPut,
        TrainQuery, TrainSort, Trains,
    },
    versions::Versions,
};
use tracersaurus_domain::{Role, rfc3339};
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, Page, QuerySpec, Secured,
    projects::{Audit, audit_of, parse},
    versions::{VersionView, view as version_view, views as version_views},
};

const TRAIN_QUERY: QuerySpec = QuerySpec {
    sorts: &["startDate", "endDate", "name"],
    default_sort: "startDate",
    filters: &[
        ("q", false),
        ("from", false),
        ("to", false),
        ("includeArchived", false),
    ],
};

const TIMELINE_QUERY: QuerySpec = QuerySpec {
    sorts: &["startDate"],
    default_sort: "startDate",
    filters: &[
        ("from", false),
        ("to", false),
        ("projectId", false),
        ("trainId", false),
        ("serviceId", false),
        ("includeArchived", false),
    ],
};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// Everything the handlers need.
#[derive(Clone)]
pub struct TrainApi {
    pub trains: Arc<Trains>,
    pub versions: Arc<Versions>,
    pub events: Arc<StageEvents>,
}

/// The train routes, wired to `api`.
pub fn routes(api: TrainApi) -> Secured {
    macro_rules! handler {
        ($api:expr, |$a:ident, $c:ident| [$($params:tt)*] $body:expr) => {{
            let api = $api.clone();
            move |Extension($c): Extension<AuthContext>, $($params)*| {
                let $a = api.clone();
                async move { $body }
            }
        }};
    }
    Secured::new()
        .route(
            MethodFilter::GET,
            "/projects/{projectId}/trains",
            READ,
            handler!(api, |a, c| [Path(p): Path<String>, uri: Uri] list_trains(
                &a, &c, &p, &uri
            )
            .await),
        )
        .route(
            MethodFilter::PUT,
            "/projects/{projectId}/trains/{name}",
            WRITE,
            handler!(api, |a, c| [Path((p, n)): Path<(String, String)>, h: HeaderMap, b: Bytes] put_train(
                &a, &c, &p, &n, &h, &b
            )
            .await),
        )
        .route(
            MethodFilter::GET,
            "/trains/{trainId}",
            READ,
            handler!(api, |a, c| [Path(id): Path<String>] get_train(&a, &c, &id)
                .await),
        )
        .route(
            MethodFilter::PATCH,
            "/trains/{trainId}",
            WRITE,
            handler!(api, |a, c| [Path(id): Path<String>, h: HeaderMap, b: Bytes] update_train(
                &a, &c, &id, &h, &b
            )
            .await),
        )
        .route(
            MethodFilter::GET,
            "/trains/{trainId}/members",
            READ,
            handler!(api, |a, c| [Path(id): Path<String>] list_train_members(
                &a, &c, &id
            )
            .await),
        )
        .route(
            MethodFilter::PUT,
            "/trains/{trainId}/members/{serviceVersionId}",
            WRITE,
            handler!(api, |a, c| [Path((t, v)): Path<(String, String)>] {
                add_train_member(&a, &c, &t, &v).await
            }),
        )
        .route(
            MethodFilter::DELETE,
            "/trains/{trainId}/members/{serviceVersionId}",
            WRITE,
            handler!(api, |a, c| [Path((t, v)): Path<(String, String)>] {
                remove_train_member(&a, &c, &t, &v).await
            }),
        )
        .route(
            MethodFilter::GET,
            "/service-versions/{serviceVersionId}/trains",
            READ,
            handler!(api, |a, c| [Path(v): Path<String>] list_version_trains(
                &a, &c, &v
            )
            .await),
        )
        .route(
            MethodFilter::GET,
            "/trains/{trainId}/milestones",
            READ,
            handler!(api, |a, c| [Path(id): Path<String>] list_milestones(
                &a, &c, &id
            )
            .await),
        )
        .route(
            MethodFilter::PUT,
            "/trains/{trainId}/milestones/{name}",
            WRITE,
            handler!(api, |a, c| [Path((t, n)): Path<(String, String)>, h: HeaderMap, b: Bytes] put_milestone(
                &a, &c, &t, &n, &h, &b
            )
            .await),
        )
        .route(
            MethodFilter::DELETE,
            "/trains/{trainId}/milestones/{name}",
            WRITE,
            handler!(api, |a, c| [Path((t, n)): Path<(String, String)>] {
                delete_milestone(&a, &c, &t, &n).await
            }),
        )
        .route(
            MethodFilter::POST,
            "/trains/{trainId}/milestones/{name}/reached",
            WRITE,
            handler!(api, |a, c| [Path((t, n)): Path<(String, String)>, h: HeaderMap, b: Bytes] {
                record_milestone_reached(&a, &c, &t, &n, &h, &b).await
            }),
        )
        .route(
            MethodFilter::GET,
            "/timeline",
            READ,
            handler!(api, |a, c| [uri: Uri] get_timeline(&a, &c, &uri).await),
        )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TrainView {
    id: String,
    project_id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    description: Option<String>,
    start_date: String,
    end_date: String,
    archived: bool,
    audit: Audit,
}

fn train_view(train: &TrainItem) -> TrainView {
    TrainView {
        id: train.id.clone(),
        project_id: train.project_id.clone(),
        name: train.name.clone(),
        description: train.description.clone(),
        start_date: train.start_date.clone(),
        end_date: train.end_date.clone(),
        archived: train.archived,
        audit: audit_of(train.created_at, &train.created_by, train.updated_at),
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TrainPutBody {
    #[schema(nullable = false)]
    description: Option<String>,
    start_date: String,
    end_date: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TrainUpdateBody {
    #[schema(nullable = false)]
    description: Option<String>,
    #[schema(nullable = false)]
    start_date: Option<String>,
    #[schema(nullable = false)]
    end_date: Option<String>,
    #[schema(nullable = false)]
    archived: Option<bool>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct TrainPage {
    items: Vec<TrainView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct TrainList {
    items: Vec<TrainView>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct TrainMembers {
    items: Vec<VersionView>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MilestoneView {
    id: String,
    train_id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    kind: Option<String>,
    planned_date: String,
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    reached_at: Option<String>,
    late: bool,
    audit: Audit,
}

fn milestone_view(m: &MilestoneItem, today: &str) -> MilestoneView {
    MilestoneView {
        id: m.id.clone(),
        train_id: m.train_id.clone(),
        name: m.name.clone(),
        kind: Some(m.kind.clone()).filter(|k| !k.is_empty()),
        planned_date: m.planned_date.clone(),
        state: if m.reached() { "reached" } else { "open" },
        reached_at: m.reached_at.map(rfc3339),
        late: m.late(today),
        audit: audit_of(m.created_at, &m.created_by, m.updated_at),
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MilestonePutBody {
    #[schema(nullable = false)]
    kind: Option<String>,
    planned_date: String,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MilestoneReachedBody {
    #[schema(nullable = false)]
    reached_at: Option<String>,
    #[schema(nullable = false)]
    reason: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct MilestoneList {
    items: Vec<MilestoneView>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StageWindowView {
    stage_id: String,
    stage_name: String,
    from: String,
    to: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TimelineTrainView {
    train: TrainView,
    milestones: Vec<MilestoneView>,
    stage_windows: Vec<StageWindowView>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct TimelineView {
    items: Vec<TimelineTrainView>,
    truncated: bool,
}

fn problem(error: TrainError) -> ApiError {
    match error {
        TrainError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        TrainError::NotFound => ApiError::not_found(),
        TrainError::Archived => ApiError::conflict("the train is archived and takes no changes"),
        TrainError::Conflict(detail) => ApiError::conflict(detail),
        TrainError::PreconditionRequired => ApiError::precondition_required(),
        TrainError::BadIfMatch => ApiError::bad_request(
            "If-Match must be one strong, quoted ETag; * and W/ are not accepted",
        ),
        TrainError::PreconditionFailed => ApiError::precondition_failed(),
        TrainError::BadCursor => ApiError::invalid_cursor(),
        TrainError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// A bad filter is the client's query (400), not a body that broke a rule.
fn query_problem(error: TrainError) -> ApiError {
    match error {
        TrainError::Invalid(problems) => ApiError::validation(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        other => problem(other),
    }
}

fn with_etag(status: StatusCode, train: &TrainItem) -> Response {
    let mut response = (status, Json(train_view(train))).into_response();
    if let Ok(value) = HeaderValue::from_str(&train.etag()) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

fn if_match(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok())
}

fn flag(value: Option<&str>, name: &str) -> Result<bool, ApiError> {
    match value {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(ApiError::validation(vec![FieldError::new(
            format!("#/query/{name}"),
            "must be true or false",
        )])),
    }
}

/// `GET /projects/{projectId}/trains`.
#[utoipa::path(
    get,
    path = "/projects/{projectId}/trains",
    operation_id = "listTrains",
    params(("projectId" = String, Path, description = "The project")),
    responses(
        (status = 200, description = "A page of trains", body = TrainPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_trains(
    api: &TrainApi,
    context: &AuthContext,
    project: &str,
    uri: &Uri,
) -> Result<Json<TrainPage>, ApiError> {
    let parsed = TRAIN_QUERY.parse(uri)?;
    let sort_text = format!(
        "{}{}",
        if parsed.sort.descending { "-" } else { "" },
        parsed.sort.field
    );
    let sort = match parsed.sort.field {
        "endDate" => TrainSort::EndDate,
        "name" => TrainSort::Name,
        _ => TrainSort::StartDate,
    };
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([made_for, key, id]) if *made_for == sort_text => Some((key.clone(), id.clone())),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let query = TrainQuery {
        q: parsed.filter_value("q").map(str::to_owned),
        from: parsed.filter_value("from").map(str::to_owned),
        to: parsed.filter_value("to").map(str::to_owned),
        include_archived: flag(parsed.filter_value("includeArchived"), "includeArchived")?,
        sort,
        descending: parsed.sort.descending,
        limit: parsed.limit,
        after,
    };
    let rows = api
        .trains
        .list(context, project, query)
        .await
        .map_err(query_problem)?;
    let page = Page::from_rows(rows, parsed.limit, |t| {
        Cursor::new(vec![sort_text.clone(), t.sort_key(sort), t.id.clone()])
    });
    Ok(Json(TrainPage {
        items: page.items.iter().map(train_view).collect(),
        next_cursor: page.next_cursor,
    }))
}

/// `PUT /projects/{projectId}/trains/{name}`: create or update by name.
#[utoipa::path(
    put,
    path = "/projects/{projectId}/trains/{name}",
    operation_id = "putTrain",
    params(
        ("projectId" = String, Path, description = "The project"),
        ("name" = String, Path, description = "Train name, percent-encoded"),
    ),
    request_body = TrainPutBody,
    responses(
        (status = 200, description = "Updated or unchanged", body = TrainView),
        (status = 201, description = "Created", body = TrainView),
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
async fn put_train(
    api: &TrainApi,
    context: &AuthContext,
    project: &str,
    name: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: TrainPutBody = parse(headers, body)?;
    let (train, created) = api
        .trains
        .put(
            context,
            project,
            name,
            if_match(headers),
            TrainPut {
                description: input.description,
                start_date: input.start_date,
                end_date: input.end_date,
            },
        )
        .await
        .map_err(problem)?;
    if !created {
        return Ok(with_etag(StatusCode::OK, &train));
    }
    let mut response = with_etag(StatusCode::CREATED, &train);
    if let Ok(value) = HeaderValue::from_str(&format!("/api/v1/trains/{}", train.id)) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    Ok(response)
}

/// `GET /trains/{trainId}`.
#[utoipa::path(
    get,
    path = "/trains/{trainId}",
    operation_id = "getTrain",
    params(("trainId" = String, Path, description = "The train")),
    responses(
        (status = 200, description = "The train", body = TrainView),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_train(api: &TrainApi, context: &AuthContext, id: &str) -> Result<Response, ApiError> {
    let train = api.trains.get(context, id).await.map_err(problem)?;
    Ok(with_etag(StatusCode::OK, &train))
}

/// `PATCH /trains/{trainId}`.
#[utoipa::path(
    patch,
    path = "/trains/{trainId}",
    operation_id = "updateTrain",
    params(("trainId" = String, Path, description = "The train")),
    request_body = TrainUpdateBody,
    responses(
        (status = 200, description = "Updated", body = TrainView),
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
async fn update_train(
    api: &TrainApi,
    context: &AuthContext,
    id: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: TrainUpdateBody = parse(headers, body)?;
    let train = api
        .trains
        .update(
            context,
            id,
            if_match(headers),
            TrainPatch {
                description: input.description,
                start_date: input.start_date,
                end_date: input.end_date,
                archived: input.archived,
            },
        )
        .await
        .map_err(problem)?;
    Ok(with_etag(StatusCode::OK, &train))
}

async fn member_views(
    api: &TrainApi,
    context: &AuthContext,
    ids: Vec<String>,
) -> Result<Vec<VersionView>, ApiError> {
    let versions = api
        .versions
        .get_many(context, &ids)
        .await
        .map_err(|_| ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE))?;
    version_views(&api.events, context, &versions).await
}

/// `GET /trains/{trainId}/members`.
#[utoipa::path(
    get,
    path = "/trains/{trainId}/members",
    operation_id = "listTrainMembers",
    params(("trainId" = String, Path, description = "The train")),
    responses(
        (status = 200, description = "The members", body = TrainMembers),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_train_members(
    api: &TrainApi,
    context: &AuthContext,
    id: &str,
) -> Result<Json<TrainMembers>, ApiError> {
    let ids = api.trains.member_ids(context, id).await.map_err(problem)?;
    Ok(Json(TrainMembers {
        items: member_views(api, context, ids).await?,
    }))
}

/// `PUT /trains/{trainId}/members/{serviceVersionId}`.
#[utoipa::path(
    put,
    path = "/trains/{trainId}/members/{serviceVersionId}",
    operation_id = "addTrainMember",
    params(
        ("trainId" = String, Path, description = "The train"),
        ("serviceVersionId" = String, Path, description = "The service version"),
    ),
    responses(
        (status = 200, description = "Already a member", body = VersionView),
        (status = 201, description = "Added", body = VersionView),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn add_train_member(
    api: &TrainApi,
    context: &AuthContext,
    train: &str,
    version: &str,
) -> Result<Response, ApiError> {
    let outcome = api
        .trains
        .add_member(context, train, version)
        .await
        .map_err(problem)?;
    let item = api
        .versions
        .get(context, version)
        .await
        .map_err(|_| ApiError::not_found())?;
    let status = if outcome == MemberOutcome::Added {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(version_view(&api.events, context, &item).await?),
    )
        .into_response())
}

/// `DELETE /trains/{trainId}/members/{serviceVersionId}`.
#[utoipa::path(
    delete,
    path = "/trains/{trainId}/members/{serviceVersionId}",
    operation_id = "removeTrainMember",
    params(
        ("trainId" = String, Path, description = "The train"),
        ("serviceVersionId" = String, Path, description = "The service version"),
    ),
    responses(
        (status = 204, description = "Removed"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn remove_train_member(
    api: &TrainApi,
    context: &AuthContext,
    train: &str,
    version: &str,
) -> Result<StatusCode, ApiError> {
    api.trains
        .remove_member(context, train, version)
        .await
        .map_err(problem)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /service-versions/{serviceVersionId}/trains`.
#[utoipa::path(
    get,
    path = "/service-versions/{serviceVersionId}/trains",
    operation_id = "listVersionTrains",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    responses(
        (status = 200, description = "The trains", body = TrainList),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_version_trains(
    api: &TrainApi,
    context: &AuthContext,
    version: &str,
) -> Result<Json<TrainList>, ApiError> {
    let trains = api
        .trains
        .version_trains(context, version)
        .await
        .map_err(problem)?;
    Ok(Json(TrainList {
        items: trains.iter().map(train_view).collect(),
    }))
}

/// `GET /trains/{trainId}/milestones`.
#[utoipa::path(
    get,
    path = "/trains/{trainId}/milestones",
    operation_id = "listMilestones",
    params(("trainId" = String, Path, description = "The train")),
    responses(
        (status = 200, description = "The milestones", body = MilestoneList),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_milestones(
    api: &TrainApi,
    context: &AuthContext,
    id: &str,
) -> Result<Json<MilestoneList>, ApiError> {
    let items = api.trains.milestones(context, id).await.map_err(problem)?;
    let today = api.trains.today();
    Ok(Json(MilestoneList {
        items: items.iter().map(|m| milestone_view(m, &today)).collect(),
    }))
}

/// `PUT /trains/{trainId}/milestones/{name}`.
#[utoipa::path(
    put,
    path = "/trains/{trainId}/milestones/{name}",
    operation_id = "putMilestone",
    params(
        ("trainId" = String, Path, description = "The train"),
        ("name" = String, Path, description = "Milestone name, percent-encoded"),
    ),
    request_body = MilestonePutBody,
    responses(
        (status = 200, description = "Updated or unchanged", body = MilestoneView),
        (status = 201, description = "Created", body = MilestoneView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn put_milestone(
    api: &TrainApi,
    context: &AuthContext,
    train: &str,
    name: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: MilestonePutBody = parse(headers, body)?;
    let (item, created) = api
        .trains
        .put_milestone(context, train, name, input.kind, input.planned_date)
        .await
        .map_err(problem)?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(milestone_view(&item, &api.trains.today()))).into_response())
}

/// `DELETE /trains/{trainId}/milestones/{name}`.
#[utoipa::path(
    delete,
    path = "/trains/{trainId}/milestones/{name}",
    operation_id = "deleteMilestone",
    params(
        ("trainId" = String, Path, description = "The train"),
        ("name" = String, Path, description = "Milestone name, percent-encoded"),
    ),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn delete_milestone(
    api: &TrainApi,
    context: &AuthContext,
    train: &str,
    name: &str,
) -> Result<StatusCode, ApiError> {
    api.trains
        .delete_milestone(context, train, name)
        .await
        .map_err(problem)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `POST /trains/{trainId}/milestones/{name}/reached`.
#[utoipa::path(
    post,
    path = "/trains/{trainId}/milestones/{name}/reached",
    operation_id = "recordMilestoneReached",
    params(
        ("trainId" = String, Path, description = "The train"),
        ("name" = String, Path, description = "Milestone name, percent-encoded"),
    ),
    request_body = MilestoneReachedBody,
    responses(
        (status = 200, description = "Recorded", body = MilestoneView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn record_milestone_reached(
    api: &TrainApi,
    context: &AuthContext,
    train: &str,
    name: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Json<MilestoneView>, ApiError> {
    let input: MilestoneReachedBody = parse(headers, body)?;
    let item = api
        .trains
        .reached(
            context,
            train,
            name,
            input.reached_at.as_deref(),
            input.reason.as_deref(),
        )
        .await
        .map_err(problem)?;
    Ok(Json(milestone_view(&item, &api.trains.today())))
}

/// `GET /timeline`: trains with milestones and stage windows in a date range.
#[utoipa::path(
    get,
    path = "/timeline",
    operation_id = "getTimeline",
    responses(
        (status = 200, description = "The timeline", body = TimelineView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_timeline(
    api: &TrainApi,
    context: &AuthContext,
    uri: &Uri,
) -> Result<Json<TimelineView>, ApiError> {
    let parsed = TIMELINE_QUERY.parse(uri)?;
    let required = |name: &str| -> Result<String, ApiError> {
        parsed.filter_value(name).map(str::to_owned).ok_or_else(|| {
            ApiError::validation(vec![FieldError::new(
                format!("#/query/{name}"),
                "is required",
            )])
        })
    };
    let query = TimelineQuery {
        from: required("from")?,
        to: required("to")?,
        project_id: parsed.filter_value("projectId").map(str::to_owned),
        train_id: parsed.filter_value("trainId").map(str::to_owned),
        service_id: parsed.filter_value("serviceId").map(str::to_owned),
        include_archived: flag(parsed.filter_value("includeArchived"), "includeArchived")?,
        limit: 0,
    };
    let timeline = api
        .trains
        .timeline(context, query)
        .await
        .map_err(query_problem_422)?;
    let today = api.trains.today();
    Ok(Json(TimelineView {
        truncated: timeline.truncated,
        items: timeline
            .items
            .iter()
            .map(|item| TimelineTrainView {
                train: train_view(&item.train),
                milestones: item
                    .milestones
                    .iter()
                    .map(|m| milestone_view(m, &today))
                    .collect(),
                stage_windows: item
                    .windows
                    .iter()
                    .map(|w| StageWindowView {
                        stage_id: w.stage_id.clone(),
                        stage_name: w.stage_name.clone(),
                        from: w.from.clone(),
                        to: w.to.clone(),
                    })
                    .collect(),
            })
            .collect(),
    }))
}

/// Malformed values are 400, a range that breaks the limits is 422 (as for the schedule).
fn query_problem_422(error: TrainError) -> ApiError {
    match error {
        TrainError::Invalid(problems) => {
            let malformed = problems
                .iter()
                .any(|p| p.message.starts_with("must be a date") || p.message == "must be an ID");
            let errors: Vec<FieldError> = problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect();
            if malformed {
                ApiError::validation(errors)
            } else {
                ApiError::unprocessable(errors)
            }
        }
        other => problem(other),
    }
}
