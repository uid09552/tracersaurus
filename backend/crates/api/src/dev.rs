//! Dev mode at the HTTP edge (design section 6): the marker header on every
//! response and the `Host` and `Origin` checks. Only [`crate::router_dev_mode`]
//! installs it.

use axum::{
    extract::Request,
    http::{HeaderName, HeaderValue, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

use crate::ApiError;

pub const DEV_MODE_HEADER: HeaderName = HeaderName::from_static("x-tracersaurus-dev-mode");

/// The host part of `authority` (`name`, `name:port`, `[v6]`, `[v6]:port`),
/// when it names this machine.
fn is_loopback_authority(authority: &str) -> bool {
    let host = match authority.strip_prefix('[') {
        Some(rest) => match rest.split_once(']') {
            Some((v6, after)) if after.is_empty() || after.starts_with(':') => {
                return v6 == "::1";
            }
            _ => return false,
        },
        None => authority.split(':').next().unwrap_or_default(),
    };
    host == "localhost" || host == "127.0.0.1"
}

fn origin_is_loopback(origin: &str) -> bool {
    origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .is_some_and(is_loopback_authority)
}

/// Refuses requests for another `Host` or from another `Origin`: a web page
/// open in the developer's browser, or a DNS-rebinding name, must not reach an
/// API that has no login. Marks every response, refusals included.
pub async fn guard(request: Request, next: Next) -> Response {
    let host_ok = request
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .is_some_and(is_loopback_authority);
    let origin_ok = request
        .headers()
        .get(header::ORIGIN)
        .is_none_or(|v| v.to_str().ok().is_some_and(origin_is_loopback));
    let mut response = if host_ok && origin_ok {
        next.run(request).await
    } else {
        ApiError::forbidden().into_response()
    };
    response
        .headers_mut()
        .insert(DEV_MODE_HEADER, HeaderValue::from_static("true"));
    response
}
