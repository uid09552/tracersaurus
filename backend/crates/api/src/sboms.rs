//! SBOM upload, history and download (task T7.1). The handlers only translate
//! HTTP; the rules live in the application's [`Sboms`] use case. The raw body
//! is read here, after authentication and the role check, so an unauthenticated
//! caller never makes the service buffer up to 10 MiB.

use std::{fmt, sync::Arc};

use axum::{
    Extension, Json,
    body::{Body, to_bytes},
    extract::Path,
    http::{HeaderMap, HeaderValue, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::MethodFilter,
};
use serde::{Deserialize, Serialize};
use tokio::sync::Semaphore;
use tracersaurus_application::{
    auth::AuthContext,
    sboms::{
        MAX_BYTES, SbomContent, SbomError, SbomFormat, SbomHeader, SbomItem, Sboms, StoreOutcome,
    },
};
use tracersaurus_domain::Role;
use utoipa::ToSchema;

use crate::{
    ApiError, Cursor, FieldError, Page, QuerySpec, Secured,
    projects::{Actor, actor_of, time},
    stack::TraceId,
};

const SBOM_QUERY: QuerySpec = QuerySpec {
    sorts: &["id"],
    default_sort: "id",
    filters: &[],
};

const READ: &[Role] = &[Role::Viewer, Role::User];
const WRITE: &[Role] = &[Role::User];

/// Uploads buffered at once. More get a 429 with `Retry-After`, so memory stays
/// bounded under load (at most this many times 10 MiB).
const CONCURRENT_UPLOADS: usize = 8;

pub fn routes(sboms: Arc<Sboms>) -> Secured {
    let (for_list, for_upload, for_get, for_content) =
        (sboms.clone(), sboms.clone(), sboms.clone(), sboms);
    let slots = Arc::new(Semaphore::new(CONCURRENT_UPLOADS));
    Secured::new()
        .route(
            MethodFilter::GET,
            "/service-versions/{serviceVersionId}/sboms",
            READ,
            move |Extension(context): Extension<AuthContext>,
                  Extension(trace): Extension<TraceId>,
                  Path(version): Path<String>,
                  uri: Uri| {
                let sboms = for_list.clone();
                async move { list_sboms(&sboms, &context, &trace, &version, &uri).await }
            },
        )
        .route(
            MethodFilter::POST,
            "/service-versions/{serviceVersionId}/sboms",
            WRITE,
            move |Extension(context): Extension<AuthContext>,
                  Extension(trace): Extension<TraceId>,
                  Path(version): Path<String>,
                  headers: HeaderMap,
                  body: Body| {
                let sboms = for_upload.clone();
                let slots = slots.clone();
                async move {
                    upload_sbom(&sboms, &slots, &context, &trace, &version, &headers, body).await
                }
            },
        )
        .route(
            MethodFilter::GET,
            "/sboms/{sbomId}",
            READ,
            move |Extension(context): Extension<AuthContext>,
                  Extension(trace): Extension<TraceId>,
                  Path(id): Path<String>| {
                let sboms = for_get.clone();
                async move { get_sbom(&sboms, &context, &trace, &id).await }
            },
        )
        .route(
            MethodFilter::GET,
            "/sboms/{sbomId}/content",
            READ,
            move |Extension(context): Extension<AuthContext>, Path(id): Path<String>| {
                let sboms = for_content.clone();
                async move { download_sbom(&sboms, &context, &id).await }
            },
        )
}

/// The problem of a failed revision, as the contract's `Problem`.
#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SbomProblem {
    #[serde(rename = "type")]
    kind: String,
    title: String,
    status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    detail: Option<String>,
    /// Not set for a failed parse.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    instance: Option<String>,
    /// The trace of the request that reads the SBOM.
    trace_id: String,
    /// Not set for a failed parse.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    errors: Option<Vec<ProblemField>>,
    /// Not set for a failed parse.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    allowed: Option<Vec<String>>,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct ProblemField {
    pointer: String,
    message: String,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SbomView {
    id: String,
    service_version_id: String,
    format: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    spec_version: Option<String>,
    sha256: String,
    size_bytes: i64,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    component_count: Option<i32>,
    licenses: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    error: Option<SbomProblem>,
    current: bool,
    uploaded_at: String,
    uploaded_by: Actor,
}

#[derive(Serialize, ToSchema)]
pub(crate) struct SbomPage {
    items: Vec<SbomView>,
    #[serde(rename = "nextCursor", skip_serializing_if = "Option::is_none")]
    #[schema(nullable = false)]
    next_cursor: Option<String>,
}

fn view(item: &SbomItem, trace: &TraceId) -> SbomView {
    SbomView {
        id: item.id.clone(),
        service_version_id: item.service_version_id.clone(),
        format: item.format.as_str(),
        spec_version: item.spec_version.clone(),
        sha256: item.sha256.clone(),
        size_bytes: item.size_bytes,
        status: item.status.as_str(),
        component_count: item.component_count,
        licenses: item.licenses.clone(),
        error: item.error.as_ref().map(|failure| SbomProblem {
            kind: "https://tracersaurus.dev/problems/sbom-parse-failed".to_owned(),
            title: failure.title.clone(),
            status: 422,
            detail: Some(failure.detail.clone()).filter(|d| !d.is_empty()),
            instance: None,
            trace_id: trace.0.clone(),
            errors: None,
            allowed: None,
        }),
        current: item.current,
        uploaded_at: time(item.uploaded_at),
        uploaded_by: actor_of(&item.uploaded_by),
    }
}

fn problem(error: SbomError) -> ApiError {
    match error {
        SbomError::NotFound => ApiError::not_found(),
        SbomError::Archived => {
            ApiError::conflict("the service version is archived and takes no SBOM uploads")
        }
        SbomError::ProjectArchived => {
            ApiError::conflict(tracersaurus_application::read_only::ARCHIVED_PROJECT)
        }
        SbomError::UnsupportedMediaType => ApiError::unsupported_media_type().with_allowed(vec![
            tracersaurus_application::sboms::CYCLONEDX.to_owned(),
            tracersaurus_application::sboms::SPDX.to_owned(),
        ]),
        SbomError::Invalid(problems) => ApiError::unprocessable(
            problems
                .into_iter()
                .map(|p| FieldError::new(p.pointer, p.message))
                .collect(),
        ),
        SbomError::BadCursor => ApiError::invalid_cursor(),
        SbomError::QuotaExceeded(exceeded) => ApiError::quota_exceeded(exceeded),
        SbomError::Unavailable => ApiError::from_status(StatusCode::SERVICE_UNAVAILABLE),
    }
}

/// Reads the top-level fields only; every other value is skipped without being
/// built, so a 10 MiB document costs no tree.
struct Top {
    bom_format: Option<serde_json::Value>,
    spec_version: Option<serde_json::Value>,
    spdx_version: Option<serde_json::Value>,
}

impl<'de> Deserialize<'de> for Top {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Top;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Top, A::Error> {
                let mut top = Top {
                    bom_format: None,
                    spec_version: None,
                    spdx_version: None,
                };
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "bomFormat" => top.bom_format = Some(map.next_value()?),
                        "specVersion" => top.spec_version = Some(map.next_value()?),
                        "spdxVersion" => top.spdx_version = Some(map.next_value()?),
                        _ => {
                            map.next_value::<serde::de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(top)
            }
        }

        deserializer.deserialize_map(Visitor)
    }
}

/// What the document declares: CycloneDX has `bomFormat` and `specVersion`,
/// SPDX has `spdxVersion`.
fn read_header(bytes: &[u8]) -> Result<SbomHeader, String> {
    let top: Top =
        serde_json::from_slice(bytes).map_err(|_| "the file is not a JSON object".to_owned())?;
    if let Some(version) = top.spdx_version {
        let version = version
            .as_str()
            .ok_or("spdxVersion must be a string")?
            .to_owned();
        return Ok(SbomHeader {
            format: SbomFormat::Spdx,
            spec_version: version,
        });
    }
    if top.bom_format.as_ref().and_then(|v| v.as_str()) == Some("CycloneDX") {
        let version = top
            .spec_version
            .as_ref()
            .and_then(|v| v.as_str())
            .ok_or("specVersion must be a string")?
            .to_owned();
        return Ok(SbomHeader {
            format: SbomFormat::Cyclonedx,
            spec_version: version,
        });
    }
    Err(
        "not a CycloneDX or SPDX JSON document: bomFormat \"CycloneDX\" or spdxVersion is missing"
            .to_owned(),
    )
}

/// `GET /service-versions/{serviceVersionId}/sboms`: newest revision first.
#[utoipa::path(
    get,
    path = "/service-versions/{serviceVersionId}/sboms",
    operation_id = "listSboms",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    responses(
        (status = 200, description = "A page of SBOMs", body = SbomPage),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn list_sboms(
    sboms: &Sboms,
    context: &AuthContext,
    trace: &TraceId,
    version: &str,
    uri: &Uri,
) -> Result<Json<SbomPage>, ApiError> {
    let parsed = SBOM_QUERY.parse(uri)?;
    let after = match parsed.cursor.as_ref().map(Cursor::values) {
        None => None,
        Some([micros, id]) => Some((
            micros.parse().map_err(|_| ApiError::invalid_cursor())?,
            id.clone(),
        )),
        Some(_) => return Err(ApiError::invalid_cursor()),
    };
    let rows = sboms
        .list(context, version, parsed.limit + 1, after)
        .await
        .map_err(problem)?;
    let page = Page::from_rows(rows, parsed.limit, |s| {
        let micros = s
            .uploaded_at
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_micros());
        Cursor::new(vec![micros.to_string(), s.id.clone()])
    });
    Ok(Json(SbomPage {
        items: page.items.iter().map(|s| view(s, trace)).collect(),
        next_cursor: page.next_cursor,
    }))
}

/// `POST /service-versions/{serviceVersionId}/sboms`.
#[utoipa::path(
    post,
    path = "/service-versions/{serviceVersionId}/sboms",
    operation_id = "uploadSbom",
    params(("serviceVersionId" = String, Path, description = "The service version")),
    responses(
        (status = 200, description = "Identical file already uploaded", body = SbomView),
        (status = 202, description = "Accepted; poll the Location until status is parsed or failed", body = SbomView),
        (status = 400, description = "Bad request"),
        (status = 401, description = "Unauthorized"),
        (status = 403, description = "Forbidden"),
        (status = 404, description = "Not found"),
        (status = 409, description = "Conflict"),
        (status = 413, description = "Payload too large"),
        (status = 415, description = "Unsupported media type"),
        (status = 422, description = "Unprocessable"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn upload_sbom(
    sboms: &Sboms,
    slots: &Semaphore,
    context: &AuthContext,
    trace: &TraceId,
    version: &str,
    headers: &HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    let Ok(_slot) = slots.try_acquire() else {
        return Err(ApiError::too_many_requests(1));
    };
    let bytes = to_bytes(body, MAX_BYTES)
        .await
        .map_err(|_| ApiError::payload_too_large())?;
    let media_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("");
    let (item, outcome) = sboms
        .upload(context, version, media_type, bytes.to_vec(), read_header)
        .await
        .map_err(problem)?;
    let status = match outcome {
        StoreOutcome::Existing => StatusCode::OK,
        StoreOutcome::Created => StatusCode::ACCEPTED,
    };
    let mut response = (status, Json(view(&item, trace))).into_response();
    if outcome == StoreOutcome::Created
        && let Ok(value) = HeaderValue::from_str(&format!("/api/v1/sboms/{}", item.id))
    {
        response.headers_mut().insert(header::LOCATION, value);
    }
    Ok(response)
}

/// `GET /sboms/{sbomId}`.
#[utoipa::path(
    get,
    path = "/sboms/{sbomId}",
    operation_id = "getSbom",
    params(("sbomId" = String, Path, description = "The SBOM revision")),
    responses(
        (status = 200, description = "The SBOM", body = SbomView),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn get_sbom(
    sboms: &Sboms,
    context: &AuthContext,
    trace: &TraceId,
    id: &str,
) -> Result<Json<SbomView>, ApiError> {
    let item = sboms.get(context, id).await.map_err(problem)?;
    Ok(Json(view(&item, trace)))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn unhex(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks(2)
        .filter_map(|pair| {
            let text = std::str::from_utf8(pair).ok()?;
            u8::from_str_radix(text, 16).ok()
        })
        .collect()
}

/// `GET /sboms/{sbomId}/content`: the stored bytes, never rendered.
#[utoipa::path(
    get,
    path = "/sboms/{sbomId}/content",
    operation_id = "downloadSbom",
    params(("sbomId" = String, Path, description = "The SBOM revision")),
    responses(
        (status = 200, description = "The uploaded bytes, unchanged"),
        (status = 401, description = "Unauthorized"),
        (status = 404, description = "Not found"),
        (status = 429, description = "Too many requests"),
    )
)]
async fn download_sbom(
    sboms: &Sboms,
    context: &AuthContext,
    id: &str,
) -> Result<Response, ApiError> {
    let SbomContent {
        bytes,
        media_type,
        sha256,
    } = sboms.content(context, id).await.map_err(problem)?;
    let mut response = (StatusCode::OK, bytes).into_response();
    let headers = response.headers_mut();
    let mut put = |name: header::HeaderName, value: String| {
        if let Ok(value) = HeaderValue::from_str(&value) {
            headers.insert(name, value);
        }
    };
    put(header::CONTENT_TYPE, media_type);
    put(
        header::HeaderName::from_static("digest"),
        format!("sha-256={}", base64(&unhex(&sha256))),
    );
    put(
        header::CONTENT_DISPOSITION,
        format!("attachment; filename=\"{sha256}.json\""),
    );
    put(
        header::HeaderName::from_static("x-content-type-options"),
        "nosniff".to_owned(),
    );
    put(header::CACHE_CONTROL, "private, no-store".to_owned());
    Ok(response)
}
