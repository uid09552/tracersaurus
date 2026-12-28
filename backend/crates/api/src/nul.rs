//! U+0000 cannot be stored in PostgreSQL. It is refused at the edge, so that it
//! is the caller's error and not a failed query (#254).

use axum::{
    extract::Request,
    http::Method,
    middleware::Next,
    response::{IntoResponse, Response},
};
use serde_json::Value;

use crate::problem::{ApiError, FieldError};

const MESSAGE: &str = "must not contain the NUL character (U+0000)";

/// Refuses a `%00` in the path or the query: the only way a URI carries a NUL.
pub(crate) async fn refuse_in_uri(request: Request, next: Next) -> Response {
    let uri = request.uri();
    if uri.path().contains("%00") {
        // A PUT names what it creates; any other method looks something up.
        return match *request.method() {
            Method::PUT => ApiError::unprocessable(vec![FieldError::new("#/path", MESSAGE)]),
            _ => ApiError::not_found(),
        }
        .into_response();
    }
    let errors: Vec<FieldError> = uri
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|pair| pair.contains("%00"))
        .map(|pair| {
            let key = pair.split('=').next().unwrap_or_default();
            FieldError::new(format!("#/query/{}", key.replace("%00", "")), MESSAGE)
        })
        .collect();
    if !errors.is_empty() {
        return ApiError::validation(errors).into_response();
    }
    next.run(request).await
}

/// The problem of the first string or name with a NUL in a JSON body, if any.
pub(crate) fn in_body(body: &[u8]) -> Option<FieldError> {
    // In valid JSON a NUL can only be written as this escape.
    if !body.windows(6).any(|window| window == br"\u0000") {
        return None;
    }
    let value: Value = serde_json::from_slice(body).ok()?;
    find(&value, &mut String::new()).map(|pointer| FieldError::new(pointer, MESSAGE))
}

fn find(value: &Value, pointer: &mut String) -> Option<String> {
    let length = pointer.len();
    let step = |pointer: &mut String, name: &str| {
        pointer.push('/');
        pointer.push_str(&name.replace('~', "~0").replace('/', "~1"));
    };
    match value {
        Value::String(text) => text.contains('\0').then(|| pointer.clone()),
        Value::Array(items) => items.iter().enumerate().find_map(|(i, item)| {
            pointer.truncate(length);
            step(pointer, &i.to_string());
            find(item, pointer)
        }),
        Value::Object(map) => map.iter().find_map(|(name, item)| {
            pointer.truncate(length);
            if name.contains('\0') {
                return Some(pointer.clone());
            }
            step(pointer, name);
            find(item, pointer)
        }),
        _ => None,
    }
}
