//! Authentication and the central role check (design sections 3 and 4).
//!
//! Every protected route is added through [`Secured::route`], which needs the
//! roles allowed for it: there is no way to add a route without them, so the
//! default is deny. Authentication runs first (401, 403, 503), then the role
//! of the route (403).

use std::sync::Arc;

use axum::{
    Extension, Json, Router,
    extract::{Request, State},
    handler::Handler,
    http::{StatusCode, header},
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{MethodFilter, on},
};
use serde::Serialize;
use tracersaurus_application::auth::{AuthContext, AuthError, AuthMethod, Authenticator};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{ApiError, Identity};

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

    /// The routes added so far.
    pub fn operations(&self) -> &[Operation] {
        &self.operations
    }

    /// `/me` and everything else the API always has.
    fn with_builtin(self) -> Self {
        self.route(MethodFilter::GET, "/me", &[Role::Viewer, Role::User], me)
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

/// The bearer token of a request, or the problem to answer with.
fn bearer(request: &Request) -> Result<&str, ApiError> {
    let headers = request.headers();
    let authorization = headers.get(header::AUTHORIZATION);
    if authorization.is_some() && headers.contains_key("x-api-key") {
        return Err(ApiError::bad_request(
            "send either X-API-Key or Authorization, not both",
        ));
    }
    // API keys are not accepted yet: no key is valid.
    let value = authorization
        .and_then(|v| v.to_str().ok())
        .ok_or_else(ApiError::unauthorized)?;
    let (scheme, token) = value.split_once(' ').ok_or_else(ApiError::unauthorized)?;
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() || token.contains(' ') {
        return Err(ApiError::unauthorized());
    }
    Ok(token)
}

/// Who is let in.
#[derive(Clone)]
pub enum Authentication {
    /// Bearer tokens of the configured identity provider.
    Tokens(Arc<Authenticator>),
    /// Dev mode: every request is this caller. Nothing in the request, not a
    /// token and not an API key, is looked at.
    Dev(Box<AuthContext>),
}

async fn authenticate(
    State(authentication): State<Authentication>,
    mut request: Request,
    next: Next,
) -> Response {
    let context = match authentication {
        Authentication::Dev(context) => *context,
        Authentication::Tokens(authenticator) => {
            // Taken out first: a request is not `Sync`, so it cannot be held
            // across an await.
            let token = match bearer(&request) {
                Ok(token) => token.to_owned(),
                Err(error) => return error.into_response(),
            };
            match token_context(&authenticator, &token).await {
                Ok(context) => context,
                Err(response) => return response,
            }
        }
    };
    let identity = Identity {
        tenant_id: context.tenant_id.to_string(),
        user: context.user_id.clone(),
    };
    request.extensions_mut().insert(context);
    let mut response = next.run(request).await;
    // For the request log: who, never the token.
    response.extensions_mut().insert(identity);
    response
}

/// The caller of a request with a bearer token, or the response to answer with.
async fn token_context(
    authenticator: &Authenticator,
    token: &str,
) -> Result<AuthContext, Response> {
    authenticator
        .authenticate(token)
        .await
        .map_err(|error| match error {
            AuthError::Unauthorized => ApiError::unauthorized().into_response(),
            AuthError::Forbidden => ApiError::forbidden().into_response(),
            AuthError::Unavailable => {
                ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE).into_response()
            }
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
