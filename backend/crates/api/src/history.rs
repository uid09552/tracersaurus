//! `listChanges`: the change history (ADR 0023). Handlers only translate HTTP;
//! the rules live in the application's [`History`] use case.

use std::sync::Arc;

use axum::{
    Extension, Json,
    http::{StatusCode, Uri},
    routing::MethodFilter,
};
use serde::Serialize;
use serde_json::Value;
use tracersaurus_application::{
    auth::AuthContext,
    history::{ChangeItem, ChangeQuery, History, HistoryError},
};
use tracersaurus_domain::{Role, parse_rfc3339, rfc3339};
use utoipa::ToSchema;

use crate::{ApiError, Cursor, FieldError, Page, QuerySpec, Secured};

const READ: &[Role] = &[Role::Viewer, Role::User];

const CHANGE_QUERY: QuerySpec = QuerySpec {
    sorts: &["at"],
    default_sort: "-at",
    filters: &[
        ("q", false),
        ("entity", false),
        ("projectId", false),
        ("serviceId", false),
        ("serviceVersionId", false),
        ("from", false),
        ("to", false),
    ],
};

/// The history route, wired to `history`.
pub fn routes(history: Arc<History>) -> Secured {
    Secured::new().route(
        MethodFilter::GET,
        "/changes",
        READ,
        move |Extension(context): Extension<AuthContext>, uri: Uri| {
            let history = history.clone();
            async move { list_changes(&history, &context, &uri).await }
        },
    )
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChangeActor {
    /// `user`, `apiKey` or `system`.
    kind: String,
    id: String,
    display_name: String,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct FieldChange {
    field: String,
    /// The value before; `null` if there was none.
    from: Value,
    /// The value after; `null` if there is none.
    to: Value,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Change {
    id: String,
    at: String,
    actor: ChangeActor,
    entity: String,
    /// `create`, `update` or `delete`.
    operation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    service_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    service_version_id: Option<String>,
    /// Name of the record when it was changed.
    subject: String,
    changes: Vec<FieldChange>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChangePage {
    items: Vec<Change>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

/// `release_notes` as `releaseNotes`.
fn camel(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    for c in name.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn view(item: &ChangeItem) -> Change {
    let changes = item
        .changes
        .as_object()
        .map(|fields| {
            fields
                .iter()
                .map(|(name, values)| FieldChange {
                    field: camel(name),
                    from: values.get(0).cloned().unwrap_or_default(),
                    to: values.get(1).cloned().unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default();
    Change {
        id: item.id.to_string(),
        at: rfc3339(item.at),
        actor: ChangeActor {
            kind: item.actor_kind.clone(),
            id: item.actor_id.clone(),
            display_name: item.actor_name.clone(),
        },
        entity: item.entity.clone(),
        operation: item.operation.clone(),
        project_id: item.project_id.clone(),
        service_id: item.service_id.clone(),
        service_version_id: item.service_version_id.clone(),
        subject: item.subject.clone(),
        changes,
    }
}

fn problem(error: HistoryError) -> ApiError {
    match error {
        HistoryError::Invalid(problems) => ApiError::validation(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        HistoryError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// `GET /changes`: what was changed, newest first.
#[utoipa::path(
    get,
    path = "/changes",
    operation_id = "listChanges",
    responses(
        (status = 200, description = "A page of changes", body = ChangePage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 429, description = "Too many requests"),
    )
)]
pub(crate) async fn list_changes(
    history: &History,
    context: &AuthContext,
    uri: &Uri,
) -> Result<Json<ChangePage>, ApiError> {
    let parsed = CHANGE_QUERY.parse(uri)?;
    let invalid = |name: &str, message: &str| {
        ApiError::validation(vec![FieldError::new(
            format!("#/query/{name}"),
            message.to_owned(),
        )])
    };
    if !parsed.sort.descending {
        return Err(invalid("sort", "only -at"));
    }
    let text = |name: &str| parsed.filter_value(name).map(str::to_owned);
    let time = |name: &str| {
        parsed
            .filter_value(name)
            .map(|t| parse_rfc3339(t).ok_or_else(|| invalid(name, tracersaurus_domain::NOT_A_TIME)))
            .transpose()
    };
    let before = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([id]) => Some(id.parse().map_err(|_| ApiError::invalid_cursor())?),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let query = ChangeQuery {
        q: text("q"),
        entity: text("entity"),
        project_id: text("projectId"),
        service_id: text("serviceId"),
        service_version_id: text("serviceVersionId"),
        from: time("from")?,
        to: time("to")?,
        before,
        limit: parsed.limit,
    };
    let rows = history.list(context, query).await.map_err(problem)?;
    let page = Page::from_rows(rows, parsed.limit, |c| Cursor::new(vec![c.id.to_string()]));
    Ok(Json(ChangePage {
        items: page.items.iter().map(view).collect(),
        next_cursor: page.next_cursor,
    }))
}
