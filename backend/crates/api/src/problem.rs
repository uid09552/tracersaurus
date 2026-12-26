//! RFC 9457 problem responses: one shape for every error, with a stable
//! `type` per kind. Nothing internal (SQL, paths, stack traces) reaches the
//! body; handlers pick a kind and a client-safe detail.

use axum::{
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::Serialize;

/// Base of the problem `type` URIs. They are identifiers; nothing is served there.
const TYPE_BASE: &str = "https://tracersaurus.dev/problems/";

/// One field problem; `pointer` is a JSON Pointer into the body or
/// `#/query/<name>` for a query parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FieldError {
    pub pointer: String,
    pub message: String,
}

impl FieldError {
    pub fn new(pointer: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            pointer: pointer.into(),
            message: message.into(),
        }
    }
}

/// An error a handler or extractor returns. Rendered as `application/problem+json`
/// by the outermost middleware, which adds the `traceId`.
#[derive(Debug, Clone)]
pub struct ApiError(Box<Inner>);

#[derive(Debug, Clone)]
struct Inner {
    status: StatusCode,
    slug: &'static str,
    title: &'static str,
    detail: Option<String>,
    errors: Vec<FieldError>,
    allowed: Vec<String>,
    retry_after: Option<u64>,
}

/// The wire form of a problem.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Body<'a> {
    r#type: String,
    title: &'a str,
    status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'a str>,
    trace_id: &'a str,
    #[serde(skip_serializing_if = "<[FieldError]>::is_empty")]
    errors: &'a [FieldError],
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    allowed: &'a [String],
}

impl ApiError {
    fn new(status: StatusCode, slug: &'static str, title: &'static str) -> Self {
        Self(Box::new(Inner {
            status,
            slug,
            title,
            detail: None,
            errors: Vec::new(),
            allowed: Vec::new(),
            retry_after: None,
        }))
    }

    fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.0.detail = Some(detail.into());
        self
    }

    /// Adds the values a client may use instead (for example allowed sort fields).
    #[must_use]
    pub fn with_allowed(mut self, allowed: Vec<String>) -> Self {
        self.0.allowed = allowed;
        self
    }

    /// 400 for a malformed request.
    pub fn bad_request(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad-request", "Bad request").with_detail(detail)
    }

    /// 400 with every field problem at once.
    pub fn validation(errors: Vec<FieldError>) -> Self {
        let mut error = Self::new(StatusCode::BAD_REQUEST, "validation", "Validation failed")
            .with_detail("the request has invalid fields");
        error.0.errors = errors;
        error
    }

    pub fn invalid_cursor() -> Self {
        Self::validation(vec![FieldError::new(
            "#/query/cursor",
            "not a valid cursor",
        )])
    }

    pub fn unauthorized() -> Self {
        Self::new(StatusCode::UNAUTHORIZED, "unauthorized", "Unauthorized")
            .with_detail("missing or invalid credentials")
    }

    pub fn forbidden() -> Self {
        Self::new(StatusCode::FORBIDDEN, "forbidden", "Forbidden")
            .with_detail("your role does not allow this")
    }

    /// 404. Also what another tenant's resource looks like.
    pub fn not_found() -> Self {
        Self::new(StatusCode::NOT_FOUND, "not-found", "Not found")
    }

    pub fn method_not_allowed() -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            "method-not-allowed",
            "Method not allowed",
        )
    }

    pub fn conflict(detail: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, "conflict", "Conflict").with_detail(detail)
    }

    /// `PUT` on an archived version: a pipeline tells it from other conflicts by its type.
    pub fn version_archived() -> Self {
        Self::new(StatusCode::CONFLICT, "version-archived", "Version archived")
            .with_detail("the version is archived; restore it with PATCH before changing it")
    }

    /// `POST /releases` with another date for a stage that is released already.
    pub fn stage_already_released(at: &str) -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "stage-already-released",
            "Stage already released",
        )
        .with_detail(format!(
            "the version was released at this stage at {at}; correct it with a stage event that supersedes the release"
        ))
    }

    /// The operator allows no webhook host: nothing can be set up.
    pub fn webhooks_disabled() -> Self {
        Self::new(
            StatusCode::CONFLICT,
            "webhooks-disabled",
            "Webhooks disabled",
        )
        .with_detail("the operator of this installation allows no webhook host")
    }

    pub fn precondition_failed() -> Self {
        Self::new(
            StatusCode::PRECONDITION_FAILED,
            "precondition-failed",
            "Precondition failed",
        )
    }

    pub fn precondition_required() -> Self {
        Self::new(
            StatusCode::PRECONDITION_REQUIRED,
            "precondition-required",
            "Precondition required",
        )
    }

    pub fn payload_too_large() -> Self {
        Self::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload-too-large",
            "Payload too large",
        )
    }

    pub fn unsupported_media_type() -> Self {
        Self::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported-media-type",
            "Unsupported media type",
        )
    }

    /// 422: valid JSON that breaks a rule; lists every field problem.
    pub fn unprocessable(errors: Vec<FieldError>) -> Self {
        let mut error = Self::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "unprocessable",
            "Unprocessable request",
        );
        error.0.errors = errors;
        error
    }

    pub fn timeout() -> Self {
        Self::new(StatusCode::REQUEST_TIMEOUT, "timeout", "Request timed out")
    }

    /// A per-tenant limit is reached: 413 for stored bytes, otherwise 429.
    /// The detail names the limit.
    pub fn quota_exceeded(exceeded: tracersaurus_application::quotas::QuotaExceeded) -> Self {
        use tracersaurus_application::quotas::Resource;
        let status = if exceeded.resource == Resource::SbomBytes {
            StatusCode::PAYLOAD_TOO_LARGE
        } else {
            StatusCode::TOO_MANY_REQUESTS
        };
        Self::new(status, "quota-exceeded", "Quota exceeded").with_detail(format!(
            "the tenant limit for {} is {}",
            exceeded.resource.name(),
            exceeded.limit
        ))
    }

    /// 429 with `Retry-After` in seconds.
    pub fn too_many_requests(retry_after_secs: u64) -> Self {
        let mut error = Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            "rate-limited",
            "Too many requests",
        );
        error.0.retry_after = Some(retry_after_secs.max(1));
        error
    }

    /// 429 when a tenant writes faster than its limit.
    pub fn write_rate_limited(retry_after_secs: u64) -> Self {
        Self::too_many_requests(retry_after_secs)
            .with_detail("the tenant write limit is reached".to_owned())
    }

    /// 429 when one caller makes MCP calls faster than its limit.
    pub fn mcp_rate_limited(retry_after_secs: u64) -> Self {
        Self::too_many_requests(retry_after_secs)
            .with_detail("the MCP call limit of this caller is reached".to_owned())
    }

    /// 503 when the service sheds load.
    pub fn overloaded() -> Self {
        let mut error = Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "overloaded",
            "Service busy",
        );
        error.0.retry_after = Some(1);
        error
    }

    /// 500. The cause is logged by the caller, never sent to the client.
    pub fn internal() -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "Internal error",
        )
        .with_detail("something went wrong; quote the traceId when you report it")
    }

    /// The problem for a bare status that some layer produced without a body.
    pub fn from_status(status: StatusCode) -> Self {
        match status {
            StatusCode::BAD_REQUEST => Self::bad_request("the request is malformed"),
            StatusCode::UNAUTHORIZED => Self::unauthorized(),
            StatusCode::FORBIDDEN => Self::forbidden(),
            StatusCode::NOT_FOUND => Self::not_found(),
            StatusCode::METHOD_NOT_ALLOWED => Self::method_not_allowed(),
            StatusCode::REQUEST_TIMEOUT => Self::timeout(),
            StatusCode::PAYLOAD_TOO_LARGE => Self::payload_too_large(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE => Self::unsupported_media_type(),
            StatusCode::TOO_MANY_REQUESTS => Self::too_many_requests(1),
            StatusCode::SERVICE_UNAVAILABLE => Self::overloaded(),
            other if other.is_client_error() => {
                Self::new(other, "client-error", "Request rejected")
            }
            _ => Self::internal(),
        }
    }

    pub fn status(&self) -> StatusCode {
        self.0.status
    }

    /// The final response, with the trace id.
    pub(crate) fn render(&self, trace_id: &str) -> Response {
        let body = Body {
            r#type: format!("{TYPE_BASE}{}", self.0.slug),
            title: self.0.title,
            status: self.0.status.as_u16(),
            detail: self.0.detail.as_deref(),
            trace_id,
            errors: &self.0.errors,
            allowed: &self.0.allowed,
        };
        let bytes = serde_json::to_vec(&body).unwrap_or_default();
        let mut response = (self.0.status, bytes).into_response();
        let headers = response.headers_mut();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        if let Some(seconds) = self.0.retry_after {
            headers.insert(header::RETRY_AFTER, HeaderValue::from(seconds));
        }
        response
    }
}

impl IntoResponse for ApiError {
    /// A placeholder response carrying the error; the outermost middleware
    /// replaces it with the rendered problem (it knows the trace id).
    fn into_response(self) -> Response {
        let mut response = self.status().into_response();
        response.extensions_mut().insert(self);
        response
    }
}
