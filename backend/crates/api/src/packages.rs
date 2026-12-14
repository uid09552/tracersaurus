//! The package read operations (task T8.1): `searchPackages`, `getPackage` and
//! `listTagKeys`. Handlers only translate HTTP; the rules live in the
//! application's [`PackageSearch`] use cases.

use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::Path,
    http::{HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::Serialize;
use tracersaurus_application::{
    auth::AuthContext,
    package_search::{
        PackageQuery, PackageSearch, PackageSort, PackageView, SearchError, TagKeyQuery, TagScope,
    },
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{ApiError, Cursor, FieldError, Page, QuerySpec, Secured};

const PACKAGE_QUERY: QuerySpec = QuerySpec {
    sorts: &["name", "version"],
    default_sort: "name",
    filters: &[
        ("purl", false),
        ("q", false),
        ("type", false),
        ("version", false),
        ("tag", true),
    ],
};

const TAG_KEY_QUERY: QuerySpec = QuerySpec {
    sorts: &["key"],
    default_sort: "key",
    filters: &[("scope", false), ("q", false)],
};

const READ: &[Role] = &[Role::Viewer, Role::User];

/// The package routes, wired to `search`.
pub fn routes(search: Arc<PackageSearch>) -> Secured {
    let (for_search, for_get, for_keys) = (search.clone(), search.clone(), search);
    Secured::new()
        .route(
            MethodFilter::GET,
            "/packages",
            READ,
            move |Extension(context): Extension<AuthContext>, uri: Uri| {
                let search = for_search.clone();
                async move { search_packages(&search, &context, &uri).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/packages/{packageId}",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>| {
                let search = for_get.clone();
                async move { get_package(&search, &context, &id).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/tag-keys",
            READ,
            move |Extension(context): Extension<AuthContext>, uri: Uri| {
                let search = for_keys.clone();
                async move { list_tag_keys(&search, &context, &uri).await }
            },
        )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PackageResponse {
    id: String,
    key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    purl: Option<String>,
    purl_missing: bool,
    #[serde(rename = "type")]
    kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    namespace: Option<String>,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    licenses: Option<Vec<String>>,
    tags: std::collections::BTreeMap<String, String>,
    dependent_count: i64,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct PackagePage {
    items: Vec<PackageResponse>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct TagKeyUsageResponse {
    key: String,
    count: i64,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct TagKeyPage {
    items: Vec<TagKeyUsageResponse>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

pub(crate) fn view(package: &PackageView) -> PackageResponse {
    PackageResponse {
        id: package.id.clone(),
        key: package.key.clone(),
        purl: package.purl.clone(),
        purl_missing: package.purl_missing,
        kind: package.kind.clone(),
        namespace: package.namespace.clone(),
        name: package.name.clone(),
        version: package.version.clone(),
        // Declared licenses come with the SBOM parser (T7.3).
        licenses: None,
        tags: package.tags.clone(),
        dependent_count: package.dependent_count,
    }
}

fn problem(error: SearchError) -> ApiError {
    match error {
        SearchError::Invalid(problems) => ApiError::validation(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        SearchError::NotFound => ApiError::not_found(),
        SearchError::BadCursor => ApiError::invalid_cursor(),
        SearchError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// `GET /packages`: the tenant's packages by purl, text, type, version and tags.
#[utoipa::path(
    get,
    path = "/packages",
    operation_id = "searchPackages",
    responses(
        (status = 200, description = "A page of packages", body = PackagePage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn search_packages(
    search: &PackageSearch,
    context: &AuthContext,
    uri: &Uri,
) -> Result<Json<PackagePage>, ApiError> {
    let parsed = PACKAGE_QUERY.parse(uri)?;
    let sort_text = format!(
        "{}{}",
        if parsed.sort.descending { "-" } else { "" },
        parsed.sort.field
    );
    let sort = if parsed.sort.field == "version" {
        PackageSort::Version
    } else {
        PackageSort::Name
    };
    // A cursor is [sort, first, second, id] and only fits the sort it was made for.
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([made_for, a, b, id]) if *made_for == sort_text => {
            Some((a.clone(), b.clone(), id.clone()))
        }
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let query = PackageQuery {
        purl: parsed.filter_value("purl").map(str::to_owned),
        q: parsed.filter_value("q").map(str::to_owned),
        kind: parsed.filter_value("type").map(str::to_owned),
        version: parsed.filter_value("version").map(str::to_owned),
        tags: parsed
            .filter_values("tag")
            .into_iter()
            .map(str::to_owned)
            .collect(),
        sort,
        descending: parsed.sort.descending,
        limit: parsed.limit,
        after,
        purl_match: None,
    };
    let rows = search.search(context, query).await.map_err(problem)?;
    let page = Page::from_rows(rows, parsed.limit, |p| {
        let version = p.version.clone().unwrap_or_default();
        let (a, b) = match sort {
            PackageSort::Name => (p.name.clone(), version),
            PackageSort::Version => (version, p.name.clone()),
        };
        Cursor::new(vec![sort_text.clone(), a, b, p.id.clone()])
    });
    Ok(Json(PackagePage {
        items: page.items.iter().map(view).collect(),
        next_cursor: page.next_cursor,
    }))
}

/// `GET /packages/{packageId}`.
#[utoipa::path(
    get,
    path = "/packages/{packageId}",
    operation_id = "getPackage",
    params(("packageId" = String, Path, description = "The package")),
    responses(
        (status = 200, description = "The package", body = PackageResponse),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_package(
    search: &PackageSearch,
    context: &AuthContext,
    id: &str,
) -> Result<Response, ApiError> {
    let package = search.get(context, id).await.map_err(problem)?;
    let mut response = (StatusCode::OK, Json(view(&package))).into_response();
    if let Ok(value) = HeaderValue::from_str(&package.etag()) {
        response.headers_mut().insert(header::ETAG, value);
    }
    Ok(response)
}

/// `GET /tag-keys`: tag keys in use, for autocomplete.
#[utoipa::path(
    get,
    path = "/tag-keys",
    operation_id = "listTagKeys",
    responses(
        (status = 200, description = "A page of tag keys", body = TagKeyPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_tag_keys(
    search: &PackageSearch,
    context: &AuthContext,
    uri: &Uri,
) -> Result<Json<TagKeyPage>, ApiError> {
    let parsed = TAG_KEY_QUERY.parse(uri)?;
    let scope = match parsed.filter_value("scope") {
        None => None,
        Some("services") => Some(TagScope::Services),
        Some("serviceVersions") => Some(TagScope::ServiceVersions),
        Some("packages") => Some(TagScope::Packages),
        Some(_) => {
            return Err(ApiError::validation(vec![FieldError::new(
                "#/query/scope",
                "must be services, serviceVersions or packages",
            )]));
        }
    };
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([key]) => Some(key.clone()),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let rows = search
        .tag_keys(
            context,
            TagKeyQuery {
                scope,
                q: parsed.filter_value("q").map(str::to_owned),
                limit: parsed.limit,
                after,
            },
        )
        .await
        .map_err(problem)?;
    let page = Page::from_rows(rows, parsed.limit, |k| Cursor::new(vec![k.key.clone()]));
    Ok(Json(TagKeyPage {
        items: page
            .items
            .iter()
            .map(|k| TagKeyUsageResponse {
                key: k.key.clone(),
                count: k.count,
            })
            .collect(),
        next_cursor: page.next_cursor,
    }))
}
