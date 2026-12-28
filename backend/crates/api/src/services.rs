//! The service operations (task T3.2): `listServices`, `createService`,
//! `getService` and `updateService`. Handlers only translate HTTP; the rules
//! live in the application's [`Services`] use case. Body and `If-Match` are
//! checked in the order the contract promises (see `projects`).

use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Extension, Json,
    body::Bytes,
    extract::Path,
    http::Uri,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize};
use tracersaurus_application::{
    auth::AuthContext,
    projects::SortField,
    services::{
        NewService, ServiceError, ServiceItem, ServicePatch, ServiceQuery, Services,
        VersionRuleInput,
    },
};
use tracersaurus_domain::{Role, VersionRule};
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, Page, QuerySpec, Secured,
    projects::{Audit, audit_of, parse},
};

const SERVICE_QUERY: QuerySpec = QuerySpec {
    sorts: &["name", "createdAt"],
    default_sort: "name",
    filters: &[("q", false), ("name", false), ("tag", true)],
};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// The four service routes, wired to `services`.
pub fn routes(services: Arc<Services>) -> Secured {
    let (for_list, for_create, for_get, for_update) = (
        services.clone(),
        services.clone(),
        services.clone(),
        services,
    );
    Secured::new()
        .route(
            MethodFilter::GET,
            "/projects/{projectId}/services",
            READ,
            move |Extension(context): Extension<AuthContext>,
                  Path(project): Path<String>,
                  uri: Uri| {
                let services = for_list.clone();
                async move { list_services(&services, &context, &project, &uri).await }
            },
        )
        .route(
            MethodFilter::POST,
            "/projects/{projectId}/services",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(project): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let services = for_create.clone();
                async move { create_service(&services, &context, &project, &headers, &body).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/services/{serviceId}",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>| {
                let services = for_get.clone();
                async move { get_service(&services, &context, &id).await }
            },
        )
        .route(
            MethodFilter::PATCH,
            "/services/{serviceId}",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(id): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let services = for_update.clone();
                async move { update_service(&services, &context, &id, &headers, &body).await }
            },
        )
}

/// What new version strings must look like (`VersionRule` in the contract).
#[derive(Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct VersionRuleBody {
    /// `semver` or `regex`.
    format: String,
    /// Only with `regex`: must match the whole version.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    pattern: Option<String>,
}

/// A rule to set, or `none` to remove it (`VersionRuleChange` in the contract).
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct VersionRuleChange {
    /// `semver`, `regex` or `none`.
    format: String,
    /// Only with `regex`: must match the whole version.
    #[schema(nullable = false)]
    pattern: Option<String>,
}

fn rule_view(rule: &VersionRule) -> VersionRuleBody {
    VersionRuleBody {
        format: rule.format().to_owned(),
        pattern: rule.text().map(str::to_owned),
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServiceView {
    id: String,
    project_id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = a_string)]
    purl: Option<String>,
    tags: BTreeMap<String, String>,
    /// The newest version that is not archived. Absent without versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = a_string)]
    latest_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    version_rule: Option<VersionRuleBody>,
    archived: bool,
    audit: Audit,
}

/// A string wrapped in `allOf`, as the contract writes `purl` and `latestVersion`
/// (a named schema plus a description).
pub(crate) fn a_string() -> utoipa::openapi::schema::Schema {
    use utoipa::openapi::schema::{AllOfBuilder, ObjectBuilder, Type};
    AllOfBuilder::new()
        .item(ObjectBuilder::new().schema_type(Type::String).build())
        .build()
        .into()
}

fn view(service: &ServiceItem) -> ServiceView {
    ServiceView {
        id: service.id.clone(),
        project_id: service.project_id.clone(),
        name: service.name.clone(),
        description: service.description.clone(),
        purl: service.purl.clone(),
        latest_version: service.latest_version.clone(),
        tags: service.tags.clone(),
        version_rule: service.version_rule.as_ref().map(rule_view),
        archived: service.archived,
        audit: audit_of(service.created_at, &service.created_by, service.updated_at),
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ServiceCreate {
    #[serde(default)]
    name: String,
    #[schema(nullable = false)]
    description: Option<String>,
    #[schema(nullable = false)]
    purl: Option<String>,
    #[serde(default)]
    tags: BTreeMap<String, String>,
    #[schema(nullable = false)]
    version_rule: Option<VersionRuleBody>,
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ServiceUpdate {
    #[schema(nullable = false)]
    description: Option<String>,
    #[schema(nullable = false)]
    purl: Option<String>,
    #[schema(nullable = false)]
    tags: Option<BTreeMap<String, String>>,
    #[schema(nullable = false)]
    archived: Option<bool>,
    #[schema(nullable = false)]
    version_rule: Option<VersionRuleChange>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ServicePage {
    items: Vec<ServiceView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

fn problem(error: ServiceError) -> ApiError {
    match error {
        ServiceError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        ServiceError::NotFound => ApiError::not_found(),
        ServiceError::ProjectArchived => {
            ApiError::conflict(tracersaurus_application::read_only::ARCHIVED_PROJECT)
        }
        ServiceError::Conflict => {
            ApiError::conflict("a service with this name already exists in the project")
        }
        ServiceError::PreconditionRequired => ApiError::precondition_required(),
        ServiceError::BadIfMatch => ApiError::bad_request(
            "If-Match must be one strong, quoted ETag; * and W/ are not accepted",
        ),
        ServiceError::PreconditionFailed => ApiError::precondition_failed(),
        ServiceError::BadCursor => ApiError::invalid_cursor(),
        ServiceError::QuotaExceeded(exceeded) => ApiError::quota_exceeded(exceeded),
        ServiceError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// A bad filter is the client's query (400), not a body that broke a rule.
fn query_problem(error: ServiceError) -> ApiError {
    match error {
        ServiceError::Invalid(problems) => ApiError::validation(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        other => problem(other),
    }
}

fn with_etag(status: StatusCode, service: &ServiceItem) -> Response {
    let mut response = (status, Json(view(service))).into_response();
    if let Ok(value) = HeaderValue::from_str(&service.etag()) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

/// `POST /projects/{projectId}/services`: register a service.
#[utoipa::path(
    post,
    path = "/projects/{projectId}/services",
    operation_id = "createService",
    params(("projectId" = String, Path, description = "The project")),
    request_body = ServiceCreate,
    responses(
        (status = 201, description = "Created", body = ServiceView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn create_service(
    services: &Services,
    context: &AuthContext,
    project: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: ServiceCreate = parse(headers, body)?;
    let made = services
        .create(
            context,
            project,
            NewService {
                name: input.name,
                description: input.description,
                purl: input.purl,
                tags: input.tags,
                version_rule: input.version_rule.map(|r| VersionRuleInput {
                    format: r.format,
                    pattern: r.pattern,
                }),
            },
        )
        .await
        .map_err(problem)?;
    let mut response = with_etag(StatusCode::CREATED, &made);
    if let Ok(value) = HeaderValue::from_str(&format!("/api/v1/services/{}", made.id)) {
        response.headers_mut().insert(header::LOCATION, value);
    }
    Ok(response)
}

/// `GET /services/{serviceId}`.
#[utoipa::path(
    get,
    path = "/services/{serviceId}",
    operation_id = "getService",
    params(("serviceId" = String, Path, description = "The service")),
    responses(
        (status = 200, description = "The service", body = ServiceView),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_service(
    services: &Services,
    context: &AuthContext,
    id: &str,
) -> Result<Response, ApiError> {
    let service = services.get(context, id).await.map_err(problem)?;
    Ok(with_etag(StatusCode::OK, &service))
}

/// `PATCH /services/{serviceId}`: change description, purl or tags, or archive.
#[utoipa::path(
    patch,
    path = "/services/{serviceId}",
    operation_id = "updateService",
    params(("serviceId" = String, Path, description = "The service")),
    request_body = ServiceUpdate,
    responses(
        (status = 200, description = "Updated", body = ServiceView),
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
async fn update_service(
    services: &Services,
    context: &AuthContext,
    id: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: ServiceUpdate = parse(headers, body)?;
    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok());
    let patch = ServicePatch {
        description: input.description,
        purl: input.purl,
        tags: input.tags,
        archived: input.archived,
        version_rule: input.version_rule.map(|r| VersionRuleInput {
            format: r.format,
            pattern: r.pattern,
        }),
    };
    let service = services
        .update(context, id, if_match, patch)
        .await
        .map_err(problem)?;
    Ok(with_etag(StatusCode::OK, &service))
}

/// `GET /projects/{projectId}/services`: search by name and tags; sorted and paged.
#[utoipa::path(
    get,
    path = "/projects/{projectId}/services",
    operation_id = "listServices",
    params(("projectId" = String, Path, description = "The project")),
    responses(
        (status = 200, description = "A page of services", body = ServicePage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_services(
    services: &Services,
    context: &AuthContext,
    project: &str,
    uri: &Uri,
) -> Result<Json<ServicePage>, ApiError> {
    let parsed = SERVICE_QUERY.parse(uri)?;
    let sort = format!(
        "{}{}",
        if parsed.sort.descending { "-" } else { "" },
        parsed.sort.field
    );
    let field = if parsed.sort.field == "createdAt" {
        SortField::CreatedAt
    } else {
        SortField::Name
    };
    // A cursor is [sort, key, id] and only fits the sort it was made for.
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([made_for, key, id]) if *made_for == sort => Some((key.clone(), id.clone())),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let query = ServiceQuery {
        q: parsed.filter_value("q").map(str::to_owned),
        name: parsed.filter_value("name").map(str::to_owned),
        tags: parsed
            .filter_values("tag")
            .into_iter()
            .map(str::to_owned)
            .collect(),
        sort: field,
        descending: parsed.sort.descending,
        limit: parsed.limit,
        after,
    };
    let rows = services
        .list(context, project, query)
        .await
        .map_err(query_problem)?;
    let page = Page::from_rows(rows, parsed.limit, |s| {
        Cursor::new(vec![sort.clone(), s.sort_key(field), s.id.clone()])
    });
    Ok(Json(ServicePage {
        items: page.items.iter().map(view).collect(),
        next_cursor: page.next_cursor,
    }))
}
