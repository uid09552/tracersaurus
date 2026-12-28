//! The stage-rule operations (task T3.3): `getStageRules` and `setStageRules`.
//! Handlers only translate HTTP; the rules live in the application's
//! [`StageRules`] use case.

use std::sync::Arc;

use axum::{
    Extension, Json,
    body::Bytes,
    extract::Path,
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize};
use tracersaurus_application::{
    auth::AuthContext,
    stage_rules::{Requirement, RuleInput, RulesView, StageRuleError, StageRules},
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{ApiError, FieldError, Secured, projects::parse};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// The two stage-rule routes, wired to `rules`.
pub fn routes(rules: Arc<StageRules>) -> Secured {
    let (for_get, for_set) = (rules.clone(), rules);
    Secured::new()
        .route(
            MethodFilter::GET,
            "/services/{serviceId}/stage-rules",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>| {
                let rules = for_get.clone();
                async move { get_stage_rules(&rules, &context, &id).await }
            },
        )
        .route(
            MethodFilter::PUT,
            "/services/{serviceId}/stage-rules",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Path(id): Path<String>,
                  headers: HeaderMap,
                  body: Bytes| {
                let rules = for_set.clone();
                async move { set_stage_rules(&rules, &context, &id, &headers, &body).await }
            },
        )
}

#[derive(Serialize, Deserialize, ToSchema, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub(crate) enum StageRequirement {
    Mandatory,
    Optional,
}

impl From<StageRequirement> for Requirement {
    fn from(value: StageRequirement) -> Self {
        match value {
            StageRequirement::Mandatory => Self::Mandatory,
            StageRequirement::Optional => Self::Optional,
        }
    }
}

impl From<Requirement> for StageRequirement {
    fn from(value: Requirement) -> Self {
        match value {
            Requirement::Mandatory => Self::Mandatory,
            Requirement::Optional => Self::Optional,
        }
    }
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StageRuleItem {
    stage_id: String,
    requirement: StageRequirement,
}

#[derive(Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StageRulesBody {
    items: Vec<StageRuleItem>,
}

fn view(rules: &RulesView) -> StageRulesBody {
    StageRulesBody {
        items: rules
            .items
            .iter()
            .map(|r| StageRuleItem {
                stage_id: r.stage_id.clone(),
                requirement: r.requirement.into(),
            })
            .collect(),
    }
}

fn with_etag(rules: &RulesView) -> Response {
    let mut response = (StatusCode::OK, Json(view(rules))).into_response();
    if let Ok(value) = HeaderValue::from_str(&rules.etag()) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

fn problem(error: StageRuleError) -> ApiError {
    match error {
        StageRuleError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        StageRuleError::NotFound => ApiError::not_found(),
        StageRuleError::ProjectArchived => {
            ApiError::conflict(tracersaurus_application::read_only::ARCHIVED_PROJECT)
        }
        StageRuleError::PreconditionRequired => ApiError::precondition_required(),
        StageRuleError::BadIfMatch => ApiError::bad_request(
            "If-Match must be one strong, quoted ETag; * and W/ are not accepted",
        ),
        StageRuleError::PreconditionFailed => ApiError::precondition_failed(),
        StageRuleError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// `GET /services/{serviceId}/stage-rules`: one rule per active stage.
#[utoipa::path(
    get,
    path = "/services/{serviceId}/stage-rules",
    operation_id = "getStageRules",
    params(("serviceId" = String, Path, description = "The service")),
    responses(
        (status = 200, description = "One rule per active stage of the project", body = StageRulesBody),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_stage_rules(
    rules: &StageRules,
    context: &AuthContext,
    id: &str,
) -> Result<Response, ApiError> {
    Ok(with_etag(&rules.get(context, id).await.map_err(problem)?))
}

/// `PUT /services/{serviceId}/stage-rules`: replace the rules of a service.
#[utoipa::path(
    put,
    path = "/services/{serviceId}/stage-rules",
    operation_id = "setStageRules",
    params(("serviceId" = String, Path, description = "The service")),
    request_body = StageRulesBody,
    responses(
        (status = 200, description = "Stored rules", body = StageRulesBody),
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
async fn set_stage_rules(
    rules: &StageRules,
    context: &AuthContext,
    id: &str,
    headers: &HeaderMap,
    body: &[u8],
) -> Result<Response, ApiError> {
    let input: StageRulesBody = parse(headers, body)?;
    let if_match = headers
        .get(header::IF_MATCH)
        .and_then(|value| value.to_str().ok());
    let items = input
        .items
        .into_iter()
        .map(|r| RuleInput {
            stage_id: r.stage_id,
            requirement: r.requirement.into(),
        })
        .collect();
    let stored = rules
        .set(context, id, if_match, items)
        .await
        .map_err(problem)?;
    Ok(with_etag(&stored))
}
