//! Authentication and the central role check (design sections 3 and 4).
//!
//! Every protected route is added through [`Secured::route`], which needs the
//! roles allowed for it: there is no way to add a route without them, so the
//! default is deny. Authentication runs first (401, 403, 503), then the role
//! of the route (403).

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Instant,
};

use axum::{
    Extension, Json, Router,
    extract::{ConnectInfo, Request, State},
    handler::Handler,
    http::{StatusCode, header},
    middleware::{Next, from_fn, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{MethodFilter, on},
};
use serde::Serialize;
use tracersaurus_application::{acting::acting, projects::Actor};
use tracersaurus_application::{
    api_keys::KeyAuthenticator,
    auth::{AuthContext, AuthError, AuthMethod, Authenticator},
};
use tracersaurus_domain::{Role, parse_api_key};
use tracing::Instrument;
use utoipa::ToSchema;

use crate::{ApiError, Identity, failed_keys::FailedKeys, nul, stack::TraceId};

/// Routes that need a caller. Add them with [`Secured::route`].
#[derive(Default)]
pub struct Secured {
    router: Router,
    operations: Vec<Operation>,
}

/// One route of the API: the HTTP method (upper case) and the path below
/// `/api/v1`, as in the specification.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Operation {
    pub method: &'static str,
    pub path: String,
}

fn method_name(method: MethodFilter) -> &'static str {
    [
        (MethodFilter::GET, "GET"),
        (MethodFilter::POST, "POST"),
        (MethodFilter::PUT, "PUT"),
        (MethodFilter::PATCH, "PATCH"),
        (MethodFilter::DELETE, "DELETE"),
    ]
    .into_iter()
    .find(|(filter, _)| *filter == method)
    .map_or("OTHER", |(_, name)| name)
}

impl Secured {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds one operation, allowed for exactly `roles`. A caller with another
    /// role gets 403.
    pub fn route<H, T>(
        mut self,
        method: MethodFilter,
        path: &str,
        roles: &'static [Role],
        handler: H,
    ) -> Self
    where
        H: Handler<T, ()>,
        T: 'static,
    {
        let route = on(method, handler).route_layer(from_fn_with_state(roles, require_roles));
        self.router = self.router.route(path, route);
        self.operations.push(Operation {
            method: method_name(method),
            path: path.to_owned(),
        });
        self
    }

    /// Adds the routes of `other`. A path with the same method in both is a
    /// wiring mistake and panics at start-up, never at request time.
    pub fn merge(mut self, other: Secured) -> Self {
        self.router = self.router.merge(other.router);
        self.operations.extend(other.operations);
        self
    }

    /// Limits the writes of each tenant to `per_minute`; 0 switches the limit
    /// off. Call it once on the finished routes, before [`v1`] or
    /// [`v1_with_mcp`], so both REST and MCP calls are counted.
    pub fn with_write_limit(mut self, per_minute: u32) -> Self {
        if per_minute > 0 {
            self.router = self.router.layer(from_fn_with_state(
                std::sync::Arc::new(crate::stack::RateLimiter::<String>::new(per_minute)),
                crate::stack::limit_writes,
            ));
        }
        self
    }

    /// The routes added so far.
    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }

    /// `/me` and everything else the API always has.
    fn with_builtin(self) -> Self {
        let mut all = self.route(MethodFilter::GET, "/me", &[Role::Viewer, Role::User], me);
        // Here so that REST and the MCP tools, which call these routes, both check.
        all.router = all.router.route_layer(from_fn(nul::refuse_in_uri));
        all
    }
}

/// The routes every service has, without any `extra` ones: what the
/// cross-tenant harness compares with the specification.
pub fn builtin_operations() -> Vec<Operation> {
    Secured::new().with_builtin().operations
}

/// 403 unless the caller's role is one of `roles`. 401 if no caller was
/// established, which would be a wiring mistake: it still denies.
async fn require_roles(
    State(roles): State<&'static [Role]>,
    request: Request,
    next: Next,
) -> Response {
    match request.extensions().get::<AuthContext>() {
        Some(context) if roles.contains(&context.role) => next.run(request).await,
        Some(_) => ApiError::forbidden().into_response(),
        None => ApiError::unauthorized().into_response(),
    }
}

/// What a request presents to prove who it is.
enum Credential {
    Bearer(String),
    Key(String),
}

fn reject_credential(request: &Request, reason: &'static str) -> ApiError {
    let trace_id = request
        .extensions()
        .get::<TraceId>()
        .map_or("", |id| id.0.as_str());
    tracing::info!(trace_id, reason, "authentication rejected");
    ApiError::unauthorized()
}

/// The credential of a request, or the problem to answer with.
fn credential(request: &Request) -> Result<Credential, ApiError> {
    let headers = request.headers();
    let authorization = headers.get(header::AUTHORIZATION);
    let key = headers.get("x-api-key");
    if authorization.is_some() && key.is_some() {
        return Err(ApiError::bad_request(
            "send either X-API-Key or Authorization, not both",
        ));
    }
    if let Some(key) = key {
        let key = key
            .to_str()
            .map_err(|_| reject_credential(request, "invalid_api_key_header"))?;
        return Ok(Credential::Key(key.to_owned()));
    }
    let value = authorization
        .ok_or_else(|| reject_credential(request, "missing_credentials"))?
        .to_str()
        .map_err(|_| reject_credential(request, "invalid_authorization_header"))?;
    let (scheme, token) = value
        .split_once(' ')
        .ok_or_else(|| reject_credential(request, "invalid_authorization_header"))?;
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() || token.contains(' ') {
        return Err(reject_credential(request, "invalid_authorization_header"));
    }
    Ok(Credential::Bearer(token.to_owned()))
}

/// Who is let in.
#[derive(Clone)]
pub enum Authentication {
    /// Bearer tokens of the configured identity provider. An `X-API-Key` is
    /// never valid here.
    Tokens(Arc<Authenticator>),
    /// Bearer tokens, and API keys in `X-API-Key` (task T4.3).
    TokensAndKeys {
        tokens: Arc<Authenticator>,
        keys: Arc<KeyAuthenticator>,
        failed: Arc<FailedKeys>,
    },
    /// Dev mode: every request is this caller. Nothing in the request, not a
    /// token and not an API key, is looked at.
    Dev(Box<AuthContext>),
}

impl Authentication {
    /// Tokens and API keys.
    pub fn with_keys(tokens: Arc<Authenticator>, keys: Arc<KeyAuthenticator>) -> Self {
        Self::TokensAndKeys {
            tokens,
            keys,
            failed: Arc::new(FailedKeys::default()),
        }
    }
}

fn source_of(request: &Request) -> IpAddr {
    request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |info| info.0.ip())
}

fn auth_problem(error: AuthError) -> Response {
    match error {
        AuthError::Unauthorized => ApiError::unauthorized().into_response(),
        AuthError::Forbidden => ApiError::forbidden().into_response(),
        AuthError::Unavailable => {
            ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE).into_response()
        }
    }
}

/// An API key: limited per source first, then checked. Every failure is the
/// same 401; only the public id is ever counted, never the secret.
async fn key_context(
    keys: &KeyAuthenticator,
    failed: &FailedKeys,
    source: IpAddr,
    text: &str,
    trace_id: &str,
) -> Result<AuthContext, Response> {
    let id = parse_api_key(text).map(|(id, _)| id);
    if let Some(seconds) = failed.retry_after(source, id, Instant::now()) {
        return Err(ApiError::too_many_requests(seconds).into_response());
    }
    keys.authenticate(text).await.map_err(|error| {
        if error == AuthError::Unauthorized {
            failed.record(source, id, Instant::now());
            tracing::info!(
                trace_id,
                reason = "invalid_api_key",
                "authentication rejected"
            );
        }
        auth_problem(error)
    })
}

async fn authenticate(
    State(authentication): State<Authentication>,
    mut request: Request,
    next: Next,
) -> Response {
    let trace_id = request
        .extensions()
        .get::<TraceId>()
        .map_or("", |id| id.0.as_str())
        .to_owned();
    let context = match authentication {
        Authentication::Dev(context) => *context,
        Authentication::Tokens(tokens) => {
            // Taken out first: a request is not `Sync`, so it cannot be held
            // across an await.
            match credential(&request) {
                Ok(Credential::Bearer(token)) => {
                    match token_context(&tokens, &token, &trace_id).await {
                        Ok(context) => context,
                        Err(response) => return response,
                    }
                }
                Ok(Credential::Key(_)) => {
                    tracing::info!(
                        trace_id,
                        reason = "api_key_not_supported",
                        "authentication rejected"
                    );
                    return ApiError::unauthorized().into_response();
                }
                Err(error) => return error.into_response(),
            }
        }
        Authentication::TokensAndKeys {
            tokens,
            keys,
            failed,
        } => {
            let source = source_of(&request);
            match credential(&request) {
                Ok(Credential::Bearer(token)) => {
                    match token_context(&tokens, &token, &trace_id).await {
                        Ok(context) => context,
                        Err(response) => return response,
                    }
                }
                Ok(Credential::Key(text)) => {
                    match key_context(&keys, &failed, source, &text, &trace_id).await {
                        Ok(context) => context,
                        Err(response) => return response,
                    }
                }
                Err(error) => return error.into_response(),
            }
        }
    };
    let identity = Identity {
        tenant_id: context.tenant_id.to_string(),
        user: context.user_id.clone(),
    };
    let actor = Actor::of(&context);
    request.extensions_mut().insert(context);
    let mut response = acting(actor, next.run(request)).await;
    // For the request log: who, never the token or the key.
    response.extensions_mut().insert(identity);
    response
}

/// The caller of a request with a bearer token, or the response to answer with.
async fn token_context(
    authenticator: &Authenticator,
    token: &str,
    trace_id: &str,
) -> Result<AuthContext, Response> {
    authenticator
        .authenticate(token)
        .instrument(tracing::info_span!("authentication", trace_id))
        .await
        .map_err(|error| {
            if error == AuthError::Unauthorized {
                tracing::info!(
                    trace_id,
                    reason = "invalid_token",
                    "authentication rejected"
                );
            }
            auth_problem(error)
        })
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TenantView {
    id: String,
    name: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Me {
    subject: String,
    display_name: String,
    tenant: TenantView,
    roles: Vec<&'static str>,
    auth_method: &'static str,
    dev_mode: bool,
}

/// `GET /me`: the caller, their tenant and role.
#[utoipa::path(
    get,
    path = "/me",
    operation_id = "getMe",
    responses(
        (status = 200, description = "The caller", body = Me),
        (status = 401, description = "Unauthorized"),
        (status = 429, description = "Too many requests"),
    )
)]
pub(crate) async fn me(Extension(context): Extension<AuthContext>) -> Json<Me> {
    Json(Me {
        subject: context.subject,
        display_name: context.display_name,
        tenant: TenantView {
            id: context.tenant_id.to_string(),
            name: context.tenant.to_string(),
        },
        roles: vec![context.role.as_str()],
        auth_method: context.method.as_str(),
        dev_mode: context.method == AuthMethod::Dev,
    })
}

/// The API under `/api/v1`: `/me` and the routes in `extra`, all behind
/// authentication and their role checks.
pub fn v1(authentication: Authentication, extra: Secured) -> Router {
    let secured = extra.with_builtin();
    Router::new().nest(
        "/api/v1",
        secured
            .router
            .route_layer(from_fn_with_state(authentication, authenticate)),
    )
}

/// Like [`v1`], and `POST /mcp` next to it (task T8b.1). Both sit behind the
/// same authentication; an MCP tool call reaches the REST routes in process
/// with the caller already established.
pub fn v1_with_mcp(authentication: Authentication, extra: Secured) -> Router {
    v1_with_mcp_options(authentication, extra, McpOptions::default())
}

/// What `/mcp` does differently from the REST routes.
#[derive(Default)]
pub struct McpOptions {
    /// Who is let in on `/mcp`, when that differs from REST: the same
    /// credentials, but tokens for the audience of the MCP clients.
    pub authentication: Option<Authentication>,
    /// Calls per minute and caller (the API key, or else the user); 0 is no limit.
    pub rate_per_minute: u32,
}

/// Like [`v1_with_mcp`], with the [`McpOptions`] applied to `/mcp` only.
pub fn v1_with_mcp_options(
    authentication: Authentication,
    extra: Secured,
    options: McpOptions,
) -> Router {
    let inner = Router::new().nest("/api/v1", extra.with_builtin().router);
    let rest_layer = from_fn_with_state(authentication.clone(), authenticate);
    let mcp_layer = from_fn_with_state(
        options.authentication.unwrap_or(authentication),
        authenticate,
    );
    let mut mcp = crate::mcp::router(inner.clone());
    if options.rate_per_minute > 0 {
        mcp = mcp.route_layer(from_fn_with_state(
            std::sync::Arc::new(crate::stack::RateLimiter::<String>::new(
                options.rate_per_minute,
            )),
            crate::stack::limit_mcp_calls,
        ));
    }
    inner
        .route_layer(rest_layer)
        .merge(mcp.route_layer(mcp_layer))
}
