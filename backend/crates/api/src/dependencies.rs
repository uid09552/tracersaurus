//! The dependency operations (task T6.2): `listDependencies`, `addDependency`
//! and `removeDependency`. Handlers only translate HTTP; the rules live in the
//! application's [`Dependencies`] use case.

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
    dependencies::{
        AddOutcome, Dependencies, DependencyError, DependencyItem, DependencyQuery, Source, Target,
        TargetInput,
    },
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, Page, QuerySpec, Secured,
    projects::{Audit, audit_of, parse},
};

const DEPENDENCY_QUERY: QuerySpec = QuerySpec {
    sorts: &["id"],
    default_sort: "id",
    filters: &[("parentPackageId", false), ("source", false), ("q", false)],
};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// The dependency routes, wired to `dependencies`.
pub fn routes(dependencies: Arc<Dependencies>) -> Secured {
    let (for_list, for_add, for_remove) =
        (dependencies.clone(), dependencies.clone(), dependencies);
    Secured::new()
        .route(
            MethodFilter::GET,
            "/service-versions/{serviceVersionId}/dependencies",
            READ,
            move |Extension(context): Extension<AuthContext>,
                  Path(version): Path<String>,
                  uri: Uri| {
                let dependencies = for_list.clone();
                async move { list_dependencies(&dependencies, &context, &version, &uri).await }
            },
        )
        .route(
            MethodFilter::POST,
            "/service-versions/{serviceVersionId}/dependencies",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(version): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let dependencies = for_add.clone();
                async move { add_dependency(&dependencies, &context, &version, &headers, &body).await }
            },
        )
        .route(
            MethodFilter::DELETE,
            "/service-versions/{serviceVersionId}/dependencies/{dependencyId}",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path((version, id)): Path<(String, String)>| {
                let dependencies = for_remove.clone();
                async move { remove_dependency(&dependencies, &context, &version, &id).await }
            },
        )
}

#[derive(Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum TargetView {
    #[serde(rename_all = "camelCase")]
    ServiceVersion {
        service_version_id: String,
        service_id: String,
        service_name: String,
        project_id: String,
        version: String,
        archived: bool,
    },
    #[serde(rename_all = "camelCase")]
    Package {
        package_id: String,
        key: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schema(nullable = false)]
        purl: Option<String>,
        purl_missing: bool,
        name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schema(nullable = false)]
        version: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        #[schema(nullable = false)]
        resolved_service_version_id: Option<String>,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        unresolved: bool,
    },
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DependencyView {
    id: String,
    service_version_id: String,
    target: TargetView,
    source: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    sbom_id: Option<String>,
    /// Optional in the contract; always sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    has_children: Option<bool>,
    audit: Audit,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct DependencyPage {
    items: Vec<DependencyView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

#[derive(Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
enum TargetBody {
    #[serde(rename_all = "camelCase")]
    ServiceVersion {
        service_version_id: String,
    },
    Package {
        purl: String,
    },
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct DependencyCreate {
    target: TargetBody,
}

fn view(item: &DependencyItem) -> DependencyView {
    let target = match &item.target {
        Target::ServiceVersion {
            id,
            service_id,
            service_name,
            project_id,
            version,
            archived,
        } => TargetView::ServiceVersion {
            service_version_id: id.clone(),
            service_id: service_id.clone(),
            service_name: service_name.clone(),
            project_id: project_id.clone(),
            version: version.clone(),
            archived: *archived,
        },
        Target::Package {
            id,
            key,
            purl,
            purl_missing,
            name,
            version,
            resolved_service_version_id,
            unresolved,
        } => TargetView::Package {
            package_id: id.clone(),
            key: key.clone(),
            purl: purl.clone(),
            purl_missing: *purl_missing,
            name: name.clone(),
            version: version.clone(),
            resolved_service_version_id: resolved_service_version_id.clone(),
            unresolved: *unresolved,
        },
    };
    DependencyView {
        id: item.id.clone(),
        service_version_id: item.service_version_id.clone(),
        target,
        source: item.source.as_str(),
        sbom_id: item.sbom_id.clone(),
        has_children: Some(item.has_children),
        audit: audit_of(item.created_at, &item.created_by, None),
    }
}

fn problem(error: DependencyError) -> ApiError {
    match error {
        DependencyError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        DependencyError::NotFound => ApiError::not_found(),
        DependencyError::ProjectArchived => {
            ApiError::conflict(tracersaurus_application::read_only::ARCHIVED_PROJECT)
        }
        DependencyError::SbomLink => ApiError::conflict(
            "a dependency that came from an SBOM cannot be removed; upload a new SBOM revision instead",
        ),
        DependencyError::BadCursor => ApiError::invalid_cursor(),
        DependencyError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// `GET /service-versions/{serviceVersionId}/dependencies`.
#[utoipa::path(
    get,
    path = "/service-versions/{serviceVersionId}/dependencies",
    operation_id = "listDependencies",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    responses(
        (status = 200, description = "A page of direct dependencies", body = DependencyPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_dependencies(
    dependencies: &Dependencies,
    context: &AuthContext,
    version: &str,
    uri: &Uri,
) -> Result<Json<DependencyPage>, ApiError> {
    let parsed = DEPENDENCY_QUERY.parse(uri)?;
    let source = match parsed.filter_value("source") {
        None => None,
        Some(text) => Some(Source::parse(text).ok_or_else(|| {
            ApiError::validation(vec![FieldError::new(
                "#/query/source",
                "must be manual or sbom",
            )])
        })?),
    };
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([id]) => Some(id.clone()),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let query = DependencyQuery {
        source,
        q: parsed.filter_value("q").map(str::to_owned),
        parent_package_id: parsed.filter_value("parentPackageId").map(str::to_owned),
        limit: parsed.limit,
        after,
    };
    let rows = dependencies
        .list(context, version, query)
        .await
        .map_err(problem)?;
    let page = Page::from_rows(rows, parsed.limit, |d| Cursor::new(vec![d.id.clone()]));
    Ok(Json(DependencyPage {
        items: page.items.iter().map(view).collect(),
        next_cursor: page.next_cursor,
    }))
}

/// `POST /service-versions/{serviceVersionId}/dependencies`.
#[utoipa::path(
    post,
    path = "/service-versions/{serviceVersionId}/dependencies",
    operation_id = "addDependency",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    request_body = DependencyCreate,
    responses(
        (status = 200, description = "Already linked", body = DependencyView),
        (status = 201, description = "Linked", body = DependencyView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn add_dependency(
    dependencies: &Dependencies,
    context: &AuthContext,
    version: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: DependencyCreate = parse(headers, body)?;
    let target = match input.target {
        TargetBody::ServiceVersion { service_version_id } => TargetInput::ServiceVersion {
            id: service_version_id,
        },
        TargetBody::Package { purl } => TargetInput::Package { purl },
    };
    let (item, outcome) = dependencies
        .add(context, version, target)
        .await
        .map_err(problem)?;
    let status = if outcome == AddOutcome::Added {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(view(&item))).into_response())
}

/// `DELETE /service-versions/{serviceVersionId}/dependencies/{dependencyId}`.
#[utoipa::path(
    delete,
    path = "/service-versions/{serviceVersionId}/dependencies/{dependencyId}",
    operation_id = "removeDependency",
    params(
        ("serviceVersionId" = String, Path, description = "The service version"),
        ("dependencyId" = String, Path, description = "The dependency"),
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
async fn remove_dependency(
    dependencies: &Dependencies,
    context: &AuthContext,
    version: &str,
    id: &str,
) -> Result<StatusCode, ApiError> {
    dependencies
        .remove(context, version, id)
        .await
        .map_err(problem)?;
    Ok(StatusCode::NO_CONTENT)
}
