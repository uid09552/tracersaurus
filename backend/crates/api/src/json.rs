//! A JSON body extractor that is strict: the right content type, no unknown
//! fields (the type must say `deny_unknown_fields`), and `garde` validation.
//! Every field problem comes back at once as a 400.

use axum::{
    body::Bytes,
    extract::{FromRequest, Request},
    http::header,
};
use garde::Validate;
use serde::de::DeserializeOwned;

use crate::{
    nul,
    problem::{ApiError, FieldError},
};

/// A validated request body.
#[derive(Debug)]
pub struct ValidJson<T>(pub T);

fn is_json(request: &Request) -> bool {
    request
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(';').next())
        .map(|media| media.trim().to_ascii_lowercase())
        .is_some_and(|media| media == "application/json" || media.ends_with("+json"))
}

/// `created_at` and `items[0].name` as JSON Pointers (`/createdAt`, `/items/0/name`).
fn pointer(path: &str) -> String {
    let mut out = String::new();
    for part in path.split(['.', '[', ']']).filter(|part| !part.is_empty()) {
        out.push('/');
        let mut upper = false;
        for c in part.chars() {
            if c == '_' {
                upper = true;
            } else if upper {
                out.extend(c.to_uppercase());
                upper = false;
            } else {
                out.push(c);
            }
        }
    }
    out
}

impl<S, T> FromRequest<S> for ValidJson<T>
where
    S: Send + Sync,
    T: DeserializeOwned + Validate<Context = ()>,
{
    type Rejection = ApiError;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        if !is_json(&request) {
            return Err(ApiError::unsupported_media_type()
                .with_allowed(vec!["application/json".to_owned()]));
        }
        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(|rejection| ApiError::from_status(rejection.status()))?;

        if let Some(error) = nul::in_body(&bytes) {
            return Err(ApiError::validation(vec![error]));
        }
        let value: T = serde_json::from_slice(&bytes).map_err(|error| {
            if error.is_data() {
                // Unknown field, wrong type or missing field: the message names the field.
                let message = error.to_string();
                let message = message.split(" at line ").next().unwrap_or(&message);
                ApiError::validation(vec![FieldError::new("", message)])
            } else {
                ApiError::bad_request("the body is not valid JSON")
            }
        })?;

        value.validate().map_err(|report| {
            ApiError::validation(
                report
                    .iter()
                    .map(|(path, error)| {
                        FieldError::new(pointer(&path.to_string()), error.to_string())
                    })
                    .collect(),
            )
        })?;
        Ok(Self(value))
    }
}
