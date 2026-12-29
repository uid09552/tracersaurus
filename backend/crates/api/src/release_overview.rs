//! The releases overview: `listReleases` and `getRelease`. The handlers
//! translate HTTP; which releases match, their status and their links live in
//! the application's [`ReleaseOverview`] use case.

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Extension, Json,
    extract::{Path, Query},
    http::{StatusCode, Uri},
    routing::MethodFilter,
};
use serde::Serialize;
use tracersaurus_application::{
    auth::AuthContext,
    release_overview::{
        LIMIT_DEFAULT, LIMIT_MAX, ReleaseCounts, ReleaseDetail, ReleaseLink, ReleaseOverview,
        ReleaseOverviewError, ReleaseQuery, ReleaseSort, ReleaseSummary,
    },
};
use tracersaurus_domain::{LinkState, ReleaseStatus, Role, TenantId, is_date};
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, ListQuery, QuerySpec, Secured,
    dependents::DependentVersionRef,
    versions::{StageStatusView, stage_status_view},
};

const READ: &[Role] = &[Role::Viewer, Role::User];

const RELEASES_QUERY: QuerySpec = QuerySpec {
    sorts: &["date", "serviceName"],
    default_sort: "date",
    filters: &[
        ("from", false),
        ("to", false),
        ("projectId", false),
        ("stageId", false),
        ("status", false),
        ("q", false),
    ],
};

/// The release routes of the overview, wired to `releases`.
pub fn routes(releases: Arc<ReleaseOverview>) -> Secured {
    let one = releases.clone();
    Secured::new()
        .route(
            MethodFilter::GET,
            "/releases",
            READ,
            move |Extension(context): Extension<AuthContext>, uri: Uri| {
                let releases = releases.clone();
                async move { list_releases(&releases, &context, &uri).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/releases/{serviceVersionId}",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>, uri: Uri| {
                let releases = one.clone();
                async move { get_release(&releases, &context, &id, &uri).await }
            },
        )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NextStageView {
    stage_id: String,
    stage_name: String,
    planned_date: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleaseLinkView {
    service_version: DependentVersionRef,
    project_name: String,
    sources: Vec<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    withdrawn: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = crate::services::a_string)]
    state: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    stage_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    planned_date: Option<String>,
}

/// A link wrapped in `allOf`, as the contract writes `firstRisk` (a named
/// schema plus a description).
fn a_link() -> utoipa::openapi::schema::Schema {
    utoipa::openapi::schema::AllOfBuilder::new()
        .item(utoipa::openapi::Ref::from_schema_name("ReleaseLinkView"))
        .build()
        .into()
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleaseSummaryView {
    service_version_id: String,
    service_id: String,
    service_name: String,
    project_id: String,
    project_name: String,
    version: String,
    tags: BTreeMap<String, String>,
    stages: Vec<StageStatusView>,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_stage: Option<NextStageView>,
    at_risk: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = a_link)]
    first_risk: Option<ReleaseLinkView>,
    upstream_count: usize,
    downstream_count: usize,
    links_truncated: bool,
    /// Only when true.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    archived: Option<bool>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleaseCountsView {
    open: u32,
    overdue: u32,
    due_soon: u32,
    released: u32,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleasePageView {
    items: Vec<ReleaseSummaryView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
    counts: ReleaseCountsView,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReleaseDetailView {
    release: ReleaseSummaryView,
    upstream: Vec<ReleaseLinkView>,
    downstream: Vec<ReleaseLinkView>,
}

fn link_view(link: &ReleaseLink) -> ReleaseLinkView {
    let row = &link.row;
    let comparison = link.comparison.as_ref();
    ReleaseLinkView {
        service_version: DependentVersionRef {
            kind: "serviceVersion",
            service_version_id: row.service_version_id.clone(),
            service_id: row.service_id.clone(),
            service_name: row.service_name.clone(),
            project_id: row.project_id.clone(),
            version: row.version.clone(),
            archived: row.archived,
        },
        project_name: row.project_name.clone(),
        sources: [(row.manual, "manual"), (row.sbom, "sbom")]
            .into_iter()
            .filter_map(|(set, name)| set.then_some(name))
            .collect(),
        withdrawn: row.withdrawn.then_some(true),
        state: comparison.map(|c| c.state.as_str()),
        stage_name: comparison.map(|c| c.stage_name.clone()),
        planned_date: comparison.and_then(|c| c.planned_date.clone()),
    }
}

fn summary_view(release: &ReleaseSummary) -> ReleaseSummaryView {
    let head = &release.head;
    ReleaseSummaryView {
        service_version_id: head.service_version_id.clone(),
        service_id: head.service_id.clone(),
        service_name: head.service_name.clone(),
        project_id: head.project_id.clone(),
        project_name: head.project_name.clone(),
        version: head.version.clone(),
        tags: head.tags.clone(),
        stages: release.stages.iter().map(stage_status_view).collect(),
        status: ReleaseStatus::as_str(release.status),
        next_stage: release.next_stage.as_ref().map(|n| NextStageView {
            stage_id: n.stage_id.clone(),
            stage_name: n.stage_name.clone(),
            planned_date: n.planned_date.clone(),
        }),
        at_risk: release
            .first_risk
            .as_ref()
            .and_then(|l| l.comparison.as_ref())
            .is_some_and(|c| c.state == LinkState::AtRisk),
        first_risk: release.first_risk.as_ref().map(link_view),
        upstream_count: release.upstream_count,
        downstream_count: release.downstream_count,
        links_truncated: release.links_truncated,
        archived: head.withdrawn.then_some(true),
    }
}

fn counts_view(counts: ReleaseCounts) -> ReleaseCountsView {
    ReleaseCountsView {
        open: counts.open,
        overdue: counts.overdue,
        due_soon: counts.due_soon,
        released: counts.released,
    }
}

fn detail_view(detail: &ReleaseDetail) -> ReleaseDetailView {
    ReleaseDetailView {
        release: summary_view(&detail.release),
        upstream: detail.upstream.iter().map(link_view).collect(),
        downstream: detail.downstream.iter().map(link_view).collect(),
    }
}

fn bad(name: &str, message: &str) -> FieldError {
    FieldError::new(format!("#/query/{name}"), message.to_owned())
}

/// The query as the application wants it, or every problem found.
fn parse(uri: &Uri) -> Result<ReleaseQuery, ApiError> {
    let parsed: ListQuery = RELEASES_QUERY.parse_with_page_size(uri, LIMIT_DEFAULT, LIMIT_MAX)?;
    let mut errors = Vec::new();
    let mut date = |name: &str| -> String {
        match parsed.filter_value(name) {
            Some(text) if is_date(text) => text.to_owned(),
            found => {
                let message = if found.is_some() {
                    "must be a date, YYYY-MM-DD"
                } else {
                    "is required"
                };
                errors.push(bad(name, message));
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
    let (project_id, stage_id) = (id("projectId"), id("stageId"));
    let status = parsed.filter_value("status").and_then(|text| {
        ReleaseStatus::parse(text).or_else(|| {
            errors.push(bad("status", "must be open, overdue or released"));
            None
        })
    });
    let q = parsed.filter_value("q").map(str::to_owned);
    if q.as_ref()
        .is_some_and(|text| !(2..=100).contains(&text.chars().count()))
    {
        errors.push(bad("q", "must be 2 to 100 characters"));
    }
    if !errors.is_empty() {
        return Err(ApiError::validation(errors));
    }
    Ok(ReleaseQuery {
        from,
        to,
        project_id,
        stage_id,
        status,
        q,
        sort: match parsed.sort.field {
            "serviceName" => ReleaseSort::ServiceName,
            _ => ReleaseSort::Date,
        },
        descending: parsed.sort.descending,
        limit: parsed.limit,
        after: parsed
            .cursor
            .as_ref()
            .map(|cursor| cursor.values().to_vec()),
    })
}

fn problem(error: ReleaseOverviewError) -> ApiError {
    match error {
        ReleaseOverviewError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        ReleaseOverviewError::BadCursor => ApiError::invalid_cursor(),
        ReleaseOverviewError::NotFound => ApiError::not_found(),
        ReleaseOverviewError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// `GET /releases`.
#[utoipa::path(
    get,
    path = "/releases",
    operation_id = "listReleases",
    params(
        ("from" = String, Query, description = "First day, YYYY-MM-DD"),
        ("to" = String, Query, description = "Last day, inclusive, at most 400 days after from"),
        ("projectId" = Option<String>, Query, description = "Only this project"),
        ("stageId" = Option<String>, Query, description = "Only releases with an entry at this stage"),
        ("status" = Option<String>, Query, description = "open, overdue or released"),
        ("q" = Option<String>, Query, description = "Literal substring of service, project or version"),
        ("sort" = Option<String>, Query, description = "date or serviceName; a leading - reverses"),
        ("limit" = Option<u32>, Query, description = "Page size, at most 50"),
        ("cursor" = Option<String>, Query, description = "From a previous page"),
    ),
    responses(
        (status = 200, description = "A page of releases", body = ReleasePageView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_releases(
    releases: &ReleaseOverview,
    context: &AuthContext,
    uri: &Uri,
) -> Result<Json<ReleasePageView>, ApiError> {
    let page = releases.list(context, parse(uri)?).await.map_err(problem)?;
    Ok(Json(ReleasePageView {
        items: page.items.iter().map(summary_view).collect(),
        next_cursor: page.next.map(|values| Cursor::new(values).encode()),
        counts: counts_view(page.counts),
    }))
}

/// `GET /releases/{serviceVersionId}`.
#[utoipa::path(
    get,
    path = "/releases/{serviceVersionId}",
    operation_id = "getRelease",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    responses(
        (status = 200, description = "The release and its direct links", body = ReleaseDetailView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_release(
    releases: &ReleaseOverview,
    context: &AuthContext,
    id: &str,
    uri: &Uri,
) -> Result<Json<ReleaseDetailView>, ApiError> {
    let Query(pairs) = Query::<Vec<(String, String)>>::try_from_uri(uri)
        .map_err(|_| ApiError::bad_request("the query string cannot be decoded"))?;
    if !pairs.is_empty() {
        return Err(ApiError::validation(
            pairs
                .iter()
                .map(|(name, _)| bad(name, "unknown parameter"))
                .collect(),
        ));
    }
    let detail = releases.get(context, id).await.map_err(problem)?;
    Ok(Json(detail_view(&detail)))
}
