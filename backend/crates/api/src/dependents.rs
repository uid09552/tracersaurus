//! `listPackageDependents` and `listServiceVersionDependents` (task T8.2). The
//! handlers only translate HTTP; the traversal is behind the application's
//! [`Dependents`] use case.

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
    dependents::{DependentError, DependentItem, DependentPage, DependentQuery, Dependents},
};
use tracersaurus_domain::{Role, parse_rfc3339, rfc3339, truncate_to_micros, unix_micros};
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, QuerySpec, Secured,
    projects::time,
    services::a_string,
    versions::{StageStatusView, stage_status_view},
};

const DEPENDENT_QUERY: QuerySpec = QuerySpec {
    sorts: &["id"],
    default_sort: "id",
    filters: &[
        ("transitive", false),
        ("projectId", false),
        ("stageId", false),
        ("includeArchived", false),
        ("asOf", false),
    ],
};

const READ: &[Role] = &[Role::Viewer, Role::User];

/// The dependents routes, wired to `dependents`.
pub fn routes(dependents: Arc<Dependents>) -> Secured {
    let for_version = dependents.clone();
    Secured::new()
        .route(
            MethodFilter::GET,
            "/packages/{packageId}/dependents",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>, uri: Uri| {
                let dependents = dependents.clone();
                async move { list_package_dependents(&dependents, &context, &id, &uri).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/service-versions/{serviceVersionId}/dependents",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>, uri: Uri| {
                let dependents = for_version.clone();
                async move { list_service_version_dependents(&dependents, &context, &id, &uri).await }
            },
        )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DependentVersionRef {
    pub(crate) kind: &'static str,
    pub(crate) service_version_id: String,
    pub(crate) service_id: String,
    pub(crate) service_name: String,
    pub(crate) project_id: String,
    pub(crate) version: String,
    #[schema(required = false)]
    pub(crate) archived: bool,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DependentView {
    service_version: DependentVersionRef,
    project_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = a_string)]
    released_at: Option<String>,
    direct: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    path: Vec<String>,
    stages: Vec<StageStatusView>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DependentPageView {
    items: Vec<DependentView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
    truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    archived_hidden: Option<u32>,
    /// The requested time, on a past list only.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = a_string)]
    as_of: Option<String>,
}

fn view(item: &DependentItem) -> DependentView {
    let row = &item.row;
    DependentView {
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
        released_at: item.released_at.map(time),
        direct: row.direct,
        path: row.path.clone(),
        stages: item.stages.iter().map(stage_status_view).collect(),
    }
}

fn problem(error: DependentError) -> ApiError {
    match error {
        DependentError::NotFound => ApiError::not_found(),
        DependentError::BadCursor => ApiError::invalid_cursor(),
        DependentError::StageRequired => ApiError::unprocessable(vec![FieldError::new(
            "#/query/asOf".to_owned(),
            "needs stageId",
        )]),
        DependentError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

fn flag(text: Option<&str>, name: &str) -> Result<bool, ApiError> {
    match text {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(ApiError::validation(vec![FieldError::new(
            format!("#/query/{name}"),
            "must be true or false",
        )])),
    }
}

fn query_of(uri: &Uri) -> Result<DependentQuery, ApiError> {
    let parsed = DEPENDENT_QUERY.parse(uri)?;
    let as_of = match parsed.filter_value("asOf") {
        None => None,
        Some(text) => Some(parse_rfc3339(text).map(truncate_to_micros).ok_or_else(|| {
            ApiError::validation(vec![FieldError::new(
                "#/query/asOf".to_owned(),
                tracersaurus_domain::NOT_A_TIME,
            )])
        })?),
    };
    // A cursor of a past list carries its time, and fits no other.
    let after = match (parsed.cursor.as_ref().map(Cursor::values), as_of) {
        (None, _) => None,
        (Some([id]), None) => Some(id.clone()),
        (Some([id, time]), Some(at)) if *time == unix_micros(at).to_string() => Some(id.clone()),
        (Some(_), _) => return Err(ApiError::invalid_cursor()),
    };
    // An ID that is not one, or is unknown, matches nothing (an empty page, never an error).
    let id_filter = |name: &str| -> Result<Option<String>, ApiError> {
        Ok(parsed.filter_value(name).map(str::to_owned))
    };
    Ok(DependentQuery {
        transitive: flag(parsed.filter_value("transitive"), "transitive")?,
        project_id: id_filter("projectId")?,
        stage_id: id_filter("stageId")?,
        include_archived: flag(parsed.filter_value("includeArchived"), "includeArchived")?,
        limit: parsed.limit,
        after,
        as_of,
    })
}

fn page_view(page: &DependentPage, as_of: Option<SystemTime>) -> Json<DependentPageView> {
    Json(DependentPageView {
        items: page.items.iter().map(view).collect(),
        next_cursor: page.next_after.as_ref().map(|id| {
            let mut values = vec![id.clone()];
            values.extend(as_of.map(|at| unix_micros(at).to_string()));
            Cursor::new(values).encode()
        }),
        as_of: as_of.map(rfc3339),
        truncated: page.truncated,
        archived_hidden: page.archived_hidden,
    })
}

/// `GET /packages/{packageId}/dependents`.
#[utoipa::path(
    get,
    path = "/packages/{packageId}/dependents",
    operation_id = "listPackageDependents",
    params(("packageId" = String, Path, description = "The package")),
    responses(
        (status = 200, description = "A page of dependent service versions", body = DependentPageView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 422, description = "asOf without stageId"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_package_dependents(
    dependents: &Dependents,
    context: &AuthContext,
    id: &str,
    uri: &Uri,
) -> Result<Json<DependentPageView>, ApiError> {
    let query = query_of(uri)?;
    let as_of = query.as_of;
    let page = dependents
        .of_package(context, id, query)
        .await
        .map_err(problem)?;
    Ok(page_view(&page, as_of))
}

/// `GET /service-versions/{serviceVersionId}/dependents`.
#[utoipa::path(
    get,
    path = "/service-versions/{serviceVersionId}/dependents",
    operation_id = "listServiceVersionDependents",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    responses(
        (status = 200, description = "A page of dependent service versions", body = DependentPageView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_service_version_dependents(
    dependents: &Dependents,
    context: &AuthContext,
    id: &str,
    uri: &Uri,
) -> Result<Json<DependentPageView>, ApiError> {
    let query = query_of(uri)?;
    // The past date is offered for packages only.
    if query.as_of.is_some() {
        return Err(ApiError::validation(vec![FieldError::new(
            "#/query/asOf".to_owned(),
            "is for the dependents of packages",
        )]));
    }
    let page = dependents
        .of_service_version(context, id, query)
        .await
        .map_err(problem)?;
    Ok(page_view(&page, None))
}
