//! The API key operations (task T4.3): `listApiKeys`, `createApiKey`,
//! `revokeApiKey` under `/me/api-keys`. Handlers only translate HTTP; the rules
//! (own keys only, role cap, expiry, no key managing keys) live in the
//! application's [`ApiKeys`] use case. The full key is in the creating response
//! only, and that response is never cached.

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
    api_keys::{ApiKeyError, ApiKeyItem, ApiKeys, NewApiKey},
    auth::AuthContext,
};
use tracersaurus_domain::{Role, rfc3339};
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, Page, QuerySpec, Secured,
    projects::{Actor, actor_of, parse},
};

const BOTH: &[Role] = &[Role::Viewer, Role::User];

const KEY_QUERY: QuerySpec = QuerySpec {
    sorts: &["createdAt"],
    default_sort: "-createdAt",
    filters: &[],
};

/// The three key routes, wired to `keys`.
pub fn routes(keys: Arc<ApiKeys>) -> Secured {
    let (for_list, for_create, for_revoke) = (keys.clone(), keys.clone(), keys);
    Secured::new()
        .route(
            MethodFilter::GET,
            "/me/api-keys",
            BOTH,
            move |Extension(context): Extension<AuthContext>, uri: Uri| {
                let keys = for_list.clone();
                async move { list_api_keys(&keys, &context, &uri).await }
            },
        )
        .route(
            MethodFilter::POST,
            "/me/api-keys",
            BOTH,
            move |Extension(context): Extension<AuthContext>, headers: HeaderMap, body: Bytes| {
                let keys = for_create.clone();
                async move { create_api_key(&keys, &context, &headers, &body).await }
            },
        )
        .route(
            MethodFilter::DELETE,
            "/me/api-keys/{apiKeyId}",
            BOTH,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>| {
                let keys = for_revoke.clone();
                async move { revoke_api_key(&keys, &context, &id).await }
            },
        )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ApiKeyView {
    id: String,
    name: String,
    role: &'static str,
    prefix: String,
    created_at: String,
    created_by: Actor,
    // Optional in the contract (api/openapi.yaml); a key always has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    expires_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    last_used_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    revoked_at: Option<String>,
}

fn view(key: &ApiKeyItem) -> ApiKeyView {
    ApiKeyView {
        id: key.id.clone(),
        name: key.name.clone(),
        role: key.role.as_str(),
        prefix: key.prefix.clone(),
        created_at: rfc3339(key.created_at),
        created_by: actor_of(&key.created_by),
        expires_at: Some(rfc3339(key.expires_at)),
        last_used_at: key.last_used_at.map(rfc3339),
        revoked_at: key.revoked_at.map(rfc3339),
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ApiKeyCreate {
    #[serde(default)]
    name: String,
    #[schema(nullable = false)]
    role: Option<String>,
    #[serde(default)]
    expires_at: String,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ApiKeyCreated {
    #[serde(rename = "apiKey")]
    api_key: ApiKeyView,
    /// The full key. Returned only in this response.
    secret: String,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ApiKeyPage {
    items: Vec<ApiKeyView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

fn problem(error: ApiKeyError) -> ApiError {
    match error {
        ApiKeyError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        ApiKeyError::Forbidden => ApiError::forbidden(),
        ApiKeyError::NotFound => ApiError::not_found(),
        ApiKeyError::BadCursor => ApiError::invalid_cursor(),
        ApiKeyError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// `GET /me/api-keys`: the caller's own keys, newest first.
#[utoipa::path(
    get,
    path = "/me/api-keys",
    operation_id = "listApiKeys",
    responses(
        (status = 200, description = "A page of keys", body = ApiKeyPage),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_api_keys(
    keys: &ApiKeys,
    context: &AuthContext,
    uri: &Uri,
) -> Result<Json<ApiKeyPage>, ApiError> {
    let parsed = KEY_QUERY.parse(uri)?;
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([at, id]) => Some((at.clone(), id.clone())),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let rows = keys
        .list(context, after, parsed.limit)
        .await
        .map_err(problem)?;
    let page = Page::from_rows(rows, parsed.limit, |k| {
        Cursor::new(vec![k.sort_key(), k.id.clone()])
    });
    Ok(Json(ApiKeyPage {
        items: page.items.iter().map(view).collect(),
        next_cursor: page.next_cursor,
    }))
}

/// `POST /me/api-keys`: creates a key for the caller. The secret is shown once.
#[utoipa::path(
    post,
    path = "/me/api-keys",
    operation_id = "createApiKey",
    request_body = ApiKeyCreate,
    responses(
        (status = 201, description = "Created. Store `secret` now; it cannot be read again.", body = ApiKeyCreated),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn create_api_key(
    keys: &ApiKeys,
    context: &AuthContext,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: ApiKeyCreate = parse(headers, body)?;
    let role = match input.role.as_deref() {
        None => None,
        Some(text) => Some(Role::parse(text).ok_or_else(|| {
            ApiError::unprocessable(vec![FieldError::new(
                "/role".to_owned(),
                "must be user or viewer".to_owned(),
            )])
        })?),
    };
    let created = keys
        .create(
            context,
            NewApiKey {
                name: input.name,
                role,
                expires_at: input.expires_at,
            },
        )
        .await
        .map_err(problem)?;
    let mut response = (
        StatusCode::CREATED,
        Json(ApiKeyCreated {
            api_key: view(&created.item),
            secret: created.key,
        }),
    )
        .into_response();
    // A secret is never stored by an intermediary.
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// `DELETE /me/api-keys/{apiKeyId}`: revokes one of the caller's keys.
#[utoipa::path(
    delete,
    path = "/me/api-keys/{apiKeyId}",
    operation_id = "revokeApiKey",
    params(("apiKeyId" = String, Path, description = "The key's public ID")),
    responses(
        (status = 204, description = "Revoked"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn revoke_api_key(
    keys: &ApiKeys,
    context: &AuthContext,
    id: &str,
) -> Result<StatusCode, ApiError> {
    keys.revoke(context, id).await.map_err(problem)?;
    Ok(StatusCode::NO_CONTENT)
}
