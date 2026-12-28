//! The webhook operations (docs/designs/webhooks.md, ADR 0028): `listWebhooks`,
//! `createWebhook`, `getWebhook`, `updateWebhook`, `deleteWebhook` and
//! `listWebhookDeliveries`. Handlers only translate HTTP; the rules live in the
//! application's [`Webhooks`] use case.
//!
//! The address and the secret are secrets: no answer holds the address, only
//! the answer to creation holds the secret, and no problem repeats what was
//! sent.

use std::sync::Arc;

use axum::{
    Extension, Json,
    body::Bytes,
    extract::Path,
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use tracersaurus_application::{
    auth::AuthContext,
    webhooks::{DeliveryItem, NewWebhook, WebhookError, WebhookItem, WebhookPatch, Webhooks},
};
use tracersaurus_domain::{Role, WebhookEventType};
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, Page, QuerySpec, Secured,
    projects::{Audit, audit_of, parse, time},
    services::a_string,
};

const WEBHOOK_QUERY: QuerySpec = QuerySpec {
    sorts: &["name"],
    default_sort: "name",
    filters: &[],
};

const DELIVERY_QUERY: QuerySpec = QuerySpec {
    sorts: &["createdAt"],
    default_sort: "-createdAt",
    filters: &[],
};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// The six webhook routes, wired to `webhooks`.
pub fn routes(webhooks: Arc<Webhooks>) -> Secured {
    let (for_list, for_create, for_get, for_update, for_delete, for_deliveries) = (
        webhooks.clone(),
        webhooks.clone(),
        webhooks.clone(),
        webhooks.clone(),
        webhooks.clone(),
        webhooks,
    );
    Secured::new()
        .route(
            MethodFilter::GET,
            "/projects/{projectId}/webhooks",
            READ,
            move |Extension(context): Extension<AuthContext>,
                  Path(project): Path<String>,
                  uri: Uri| {
                let webhooks = for_list.clone();
                async move { list_webhooks(&webhooks, &context, &project, &uri).await }
            },
        )
        .route(
            MethodFilter::POST,
            "/projects/{projectId}/webhooks",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(project): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let webhooks = for_create.clone();
                async move { create_webhook(&webhooks, &context, &project, &headers, &body).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/webhooks/{webhookId}",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>| {
                let webhooks = for_get.clone();
                async move { get_webhook(&webhooks, &context, &id).await }
            },
        )
        .route(
            MethodFilter::PATCH,
            "/webhooks/{webhookId}",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(id): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let webhooks = for_update.clone();
                async move { update_webhook(&webhooks, &context, &id, &headers, &body).await }
            },
        )
        .route(
            MethodFilter::DELETE,
            "/webhooks/{webhookId}",
            WRITE,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>| {
                let webhooks = for_delete.clone();
                async move { delete_webhook(&webhooks, &context, &id).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/webhooks/{webhookId}/deliveries",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>, uri: Uri| {
                let webhooks = for_deliveries.clone();
                async move { list_webhook_deliveries(&webhooks, &context, &id, &uri).await }
            },
        )
}

/// A webhook (`Webhook` in the contract). The address is never part of it.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WebhookView {
    id: String,
    project_id: String,
    name: String,
    host: String,
    events: Vec<String>,
    active: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false, schema_with = a_string)]
    paused_at: Option<String>,
    audit: Audit,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct WebhookCreated {
    webhook: WebhookView,
    /// Shown this once.
    secret: String,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct WebhookPage {
    items: Vec<WebhookView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WebhookDeliveryView {
    id: String,
    r#type: String,
    stage_event_id: String,
    /// `waiting`, `succeeded` or `failed`.
    state: String,
    attempts: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    last_status_code: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    last_error: Option<String>,
    created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    finished_at: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct WebhookDeliveryPage {
    items: Vec<WebhookDeliveryView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

/// Not `Debug`: the address is a secret.
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct WebhookCreate {
    #[serde(default)]
    name: String,
    #[serde(default)]
    url: String,
    #[serde(default)]
    events: Vec<String>,
    #[schema(nullable = false)]
    active: Option<bool>,
}

/// Not `Debug`: the address is a secret.
#[derive(Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct WebhookUpdate {
    #[schema(nullable = false)]
    name: Option<String>,
    #[schema(nullable = false)]
    url: Option<String>,
    #[schema(nullable = false)]
    events: Option<Vec<String>>,
    #[schema(nullable = false)]
    active: Option<bool>,
}

/// Like [`parse`], but a problem never quotes a value of the body: the parser's
/// own message would repeat the address.
fn parse_secret<T: DeserializeOwned>(headers: &HeaderMap, body: &[u8]) -> Result<T, ApiError> {
    let value: Value = parse(headers, body)?;
    serde_json::from_value(value).map_err(|_| {
        ApiError::unprocessable(vec![FieldError::new(
            "",
            "a field is unknown or has the wrong type",
        )])
    })
}

fn view(webhook: &WebhookItem) -> WebhookView {
    WebhookView {
        id: webhook.id.clone(),
        project_id: webhook.project_id.clone(),
        name: webhook.name.clone(),
        host: webhook.host.clone(),
        events: webhook
            .events
            .iter()
            .copied()
            .map(WebhookEventType::as_str)
            .map(str::to_owned)
            .collect(),
        active: webhook.active,
        paused_at: webhook.paused_at.map(time),
        audit: audit_of(webhook.created_at, &webhook.created_by, webhook.updated_at),
    }
}

fn delivery_view(delivery: &DeliveryItem) -> WebhookDeliveryView {
    WebhookDeliveryView {
        id: delivery.id.clone(),
        r#type: delivery.event_type.as_str().to_owned(),
        stage_event_id: delivery.stage_event_id.clone(),
        state: delivery.state.as_str().to_owned(),
        attempts: delivery.attempts,
        last_status_code: delivery.last_status_code,
        last_error: delivery.last_error.map(|e| e.as_str().to_owned()),
        created_at: time(delivery.created_at),
        finished_at: delivery.finished_at.map(time),
    }
}

fn problem(error: WebhookError) -> ApiError {
    match error {
        WebhookError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        WebhookError::Forbidden => ApiError::forbidden(),
        WebhookError::NotFound => ApiError::not_found(),
        WebhookError::NameTaken => {
            ApiError::conflict("a webhook with this name already exists in the project")
        }
        WebhookError::TooMany => ApiError::conflict("the project has as many webhooks as it may"),
        WebhookError::ProjectArchived => {
            ApiError::conflict(tracersaurus_application::read_only::ARCHIVED_PROJECT)
        }
        WebhookError::Disabled => ApiError::webhooks_disabled(),
        WebhookError::PreconditionRequired => ApiError::precondition_required(),
        WebhookError::BadIfMatch => ApiError::bad_request(
            "If-Match must be one strong, quoted ETag; * and W/ are not accepted",
        ),
        WebhookError::PreconditionFailed => ApiError::precondition_failed(),
        WebhookError::BadCursor => ApiError::invalid_cursor(),
        WebhookError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

fn with_etag(status: StatusCode, webhook: &WebhookItem, body: impl Serialize) -> Response {
    let mut response = (status, Json(body)).into_response();
    if let Ok(value) = HeaderValue::from_str(&webhook.etag()) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

fn only_one_order(message: &str) -> ApiError {
    ApiError::validation(vec![FieldError::new("#/query/sort", message.to_owned())])
}

fn after(cursor: Option<&Cursor>) -> Result<Option<(String, String)>, ApiError> {
    match cursor.map(Cursor::values) {
        None => Ok(None),
        Some([key, id]) => Ok(Some((key.clone(), id.clone()))),
        Some(_) => Err(ApiError::invalid_cursor()),
    }
}

/// `GET /projects/{projectId}/webhooks`: by name.
#[utoipa::path(
    get,
    path = "/projects/{projectId}/webhooks",
    operation_id = "listWebhooks",
    params(("projectId" = String, Path, description = "The project")),
    responses(
        (status = 200, description = "A page of webhooks", body = WebhookPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
pub(crate) async fn list_webhooks(
    webhooks: &Webhooks,
    context: &AuthContext,
    project: &str,
    uri: &Uri,
) -> Result<Json<WebhookPage>, ApiError> {
    let parsed = WEBHOOK_QUERY.parse(uri)?;
    if parsed.sort.descending {
        return Err(only_one_order("only name"));
    }
    let after = after(parsed.cursor.as_ref())?;
    let rows = webhooks
        .list(context, project, after, parsed.limit)
        .await
        .map_err(problem)?;
    let page = Page::from_rows(rows, parsed.limit, |w| {
        Cursor::new(vec![w.name.clone(), w.id.clone()])
    });
    Ok(Json(WebhookPage {
        items: page.items.iter().map(view).collect(),
        next_cursor: page.next_cursor,
    }))
}

/// `POST /projects/{projectId}/webhooks`: the answer holds the secret.
#[utoipa::path(
    post,
    path = "/projects/{projectId}/webhooks",
    operation_id = "createWebhook",
    params(("projectId" = String, Path, description = "The project")),
    request_body = WebhookCreate,
    responses(
        (status = 201, description = "Created", body = WebhookCreated),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
pub(crate) async fn create_webhook(
    webhooks: &Webhooks,
    context: &AuthContext,
    project: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: WebhookCreate = parse_secret(headers, body)?;
    let made = webhooks
        .create(
            context,
            project,
            NewWebhook {
                name: input.name,
                url: input.url,
                events: input.events,
                active: input.active,
            },
        )
        .await
        .map_err(problem)?;
    let mut response = with_etag(
        StatusCode::CREATED,
        &made.webhook,
        WebhookCreated {
            webhook: view(&made.webhook),
            secret: made.secret.expose().to_owned(),
        },
    );
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&format!("/api/v1/webhooks/{}", made.webhook.id)) {
        headers.insert(header::LOCATION, value);
    }
    // A secret is never stored by an intermediary.
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

/// `GET /webhooks/{webhookId}`.
#[utoipa::path(
    get,
    path = "/webhooks/{webhookId}",
    operation_id = "getWebhook",
    params(("webhookId" = String, Path, description = "The webhook")),
    responses(
        (status = 200, description = "The webhook", body = WebhookView),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
pub(crate) async fn get_webhook(
    webhooks: &Webhooks,
    context: &AuthContext,
    id: &str,
) -> Result<Response, ApiError> {
    let webhook = webhooks.get(context, id).await.map_err(problem)?;
    Ok(with_etag(StatusCode::OK, &webhook, view(&webhook)))
}

/// `PATCH /webhooks/{webhookId}`: change it, switch it off or back on.
#[utoipa::path(
    patch,
    path = "/webhooks/{webhookId}",
    operation_id = "updateWebhook",
    params(("webhookId" = String, Path, description = "The webhook")),
    request_body = WebhookUpdate,
    responses(
        (status = 200, description = "Updated", body = WebhookView),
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
pub(crate) async fn update_webhook(
    webhooks: &Webhooks,
    context: &AuthContext,
    id: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: WebhookUpdate = parse_secret(headers, body)?;
    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok());
    let patch = WebhookPatch {
        name: input.name,
        url: input.url,
        events: input.events,
        active: input.active,
    };
    let webhook = webhooks
        .update(context, id, if_match, patch)
        .await
        .map_err(problem)?;
    Ok(with_etag(StatusCode::OK, &webhook, view(&webhook)))
}

/// `DELETE /webhooks/{webhookId}`: with its deliveries.
#[utoipa::path(
    delete,
    path = "/webhooks/{webhookId}",
    operation_id = "deleteWebhook",
    params(("webhookId" = String, Path, description = "The webhook")),
    responses(
        (status = 204, description = "Deleted"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 429, description = "Too many requests"),
    )
)]
pub(crate) async fn delete_webhook(
    webhooks: &Webhooks,
    context: &AuthContext,
    id: &str,
) -> Result<StatusCode, ApiError> {
    webhooks.delete(context, id).await.map_err(problem)?;
    Ok(StatusCode::NO_CONTENT)
}

/// `GET /webhooks/{webhookId}/deliveries`: what was sent, newest first.
#[utoipa::path(
    get,
    path = "/webhooks/{webhookId}/deliveries",
    operation_id = "listWebhookDeliveries",
    params(("webhookId" = String, Path, description = "The webhook")),
    responses(
        (status = 200, description = "A page of deliveries", body = WebhookDeliveryPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
pub(crate) async fn list_webhook_deliveries(
    webhooks: &Webhooks,
    context: &AuthContext,
    id: &str,
    uri: &Uri,
) -> Result<Json<WebhookDeliveryPage>, ApiError> {
    let parsed = DELIVERY_QUERY.parse(uri)?;
    if !parsed.sort.descending {
        return Err(only_one_order("only -createdAt"));
    }
    let after = after(parsed.cursor.as_ref())?;
    let rows = webhooks
        .deliveries(context, id, after, parsed.limit)
        .await
        .map_err(problem)?;
    let page = Page::from_rows(rows, parsed.limit, |d| {
        Cursor::new(vec![d.sort_key(), d.id.clone()])
    });
    Ok(Json(WebhookDeliveryPage {
        items: page.items.iter().map(delivery_view).collect(),
        next_cursor: page.next_cursor,
    }))
}
