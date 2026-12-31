//! Use-case tests for SBOM upload (task T7.1), against an in-memory store.

use crate::read_only::{ArchivedProjects, Owner, Unreachable};
use std::{
    sync::{Arc, Mutex},
    time::UNIX_EPOCH,
};

use tracersaurus_domain::{Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog},
    projects::Actor,
    sboms::{
        CYCLONEDX, NewSbom, SPDX, SbomAfter, SbomContent, SbomError, SbomFormat, SbomHeader,
        SbomItem, SbomRepository, SbomStatus, Sboms, StoreOutcome,
    },
};

type Fut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const V1: &str = "11111111-1111-4111-8111-111111111111";
const ARCHIVED: &str = "22222222-2222-4222-8222-222222222222";
const MISSING: &str = "99999999-9999-4999-8999-999999999999";

#[derive(Default)]
struct Audit(Mutex<Vec<AuditEvent>>);

impl AuditLog for Audit {
    fn record(&self, event: &AuditEvent) {
        if let Ok(mut events) = self.0.lock() {
            events.push(event.clone());
        }
    }
}

/// Stores every call, answers `Created`.
#[derive(Default)]
struct Store(Mutex<Vec<NewSbom>>);

fn item(sbom: &NewSbom, actor: Actor) -> SbomItem {
    SbomItem {
        id: "33333333-3333-4333-8333-333333333333".to_owned(),
        service_version_id: V1.to_owned(),
        format: sbom.header.format,
        spec_version: Some(sbom.header.spec_version.clone()),
        sha256: "0".repeat(64),
        size_bytes: i64::try_from(sbom.bytes.len()).unwrap_or(0),
        status: SbomStatus::Pending,
        component_count: None,
        licenses: Vec::new(),
        error: None,
        current: false,
        uploaded_at: UNIX_EPOCH,
        uploaded_by: actor,
    }
}

impl ArchivedProjects for Store {
    fn in_archived_project<'a>(
        &'a self,
        _: &'a TenantId,
        _: Owner<'a>,
    ) -> Fut<'a, Result<bool, Unreachable>> {
        Box::pin(async { Ok(false) })
    }
}

impl SbomRepository for Store {
    fn version_state<'a>(
        &'a self,
        _: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<Option<bool>, SbomError>> {
        Box::pin(async move {
            Ok(match id {
                V1 => Some(false),
                ARCHIVED => Some(true),
                _ => None,
            })
        })
    }

    fn store<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a str,
        sbom: NewSbom,
        actor: Actor,
    ) -> Fut<'a, Result<(SbomItem, StoreOutcome), SbomError>> {
        Box::pin(async move {
            let made = item(&sbom, actor);
            if let Ok(mut all) = self.0.lock() {
                all.push(sbom);
            }
            Ok((made, StoreOutcome::Created))
        })
    }

    fn list<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a str,
        _: u32,
        _: Option<&'a SbomAfter>,
    ) -> Fut<'a, Result<Vec<SbomItem>, SbomError>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn get<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a str,
    ) -> Fut<'a, Result<Option<SbomItem>, SbomError>> {
        Box::pin(async { Ok(None) })
    }

    fn content<'a>(
        &'a self,
        _: &'a TenantId,
        _: &'a str,
    ) -> Fut<'a, Result<Option<SbomContent>, SbomError>> {
        Box::pin(async { Ok(None) })
    }
}

fn context() -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new(ACME)?,
        tenant: TenantName::new("acme")?,
        user_id: "u-1".to_owned(),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
        api_key_id: None,
    })
}

fn header(format: SbomFormat, version: &str) -> impl FnOnce(&[u8]) -> Result<SbomHeader, String> {
    let version = version.to_owned();
    move |_| {
        Ok(SbomHeader {
            format,
            spec_version: version,
        })
    }
}

fn sboms(store: Arc<Store>, audit: Arc<Audit>) -> Sboms {
    Sboms::new(store, audit)
}

#[tokio::test]
async fn a_valid_upload_is_stored_and_audited() -> Result<(), Box<dyn std::error::Error>> {
    let store = Arc::new(Store::default());
    let audit = Arc::new(Audit::default());
    let (item, outcome) = sboms(store.clone(), audit.clone())
        .upload(
            &context()?,
            V1,
            CYCLONEDX,
            b"{}".to_vec(),
            header(SbomFormat::Cyclonedx, "1.5"),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(outcome, StoreOutcome::Created);
    assert_eq!(item.status, SbomStatus::Pending);
    assert_eq!(store.0.lock().map_err(|e| e.to_string())?.len(), 1);
    let events = audit.0.lock().map_err(|e| e.to_string())?;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].resource.as_deref(), Some("sbom"));
    Ok(())
}

#[tokio::test]
async fn an_unknown_version_is_not_found_before_anything_else()
-> Result<(), Box<dyn std::error::Error>> {
    // Wrong media type and bad document too: the version is checked first.
    let result = sboms(Arc::new(Store::default()), Arc::new(Audit::default()))
        .upload(&context()?, MISSING, "text/plain", Vec::new(), |_| {
            Err("bad".to_owned())
        })
        .await;
    assert_eq!(result, Err(SbomError::NotFound));
    let result = sboms(Arc::new(Store::default()), Arc::new(Audit::default()))
        .upload(
            &context()?,
            "not-an-id",
            CYCLONEDX,
            b"{}".to_vec(),
            header(SbomFormat::Cyclonedx, "1.5"),
        )
        .await;
    assert_eq!(result, Err(SbomError::NotFound));
    Ok(())
}

#[tokio::test]
async fn other_media_types_are_unsupported_and_nothing_is_stored()
-> Result<(), Box<dyn std::error::Error>> {
    let store = Arc::new(Store::default());
    for media in ["application/json", "text/plain", ""] {
        let result = sboms(store.clone(), Arc::new(Audit::default()))
            .upload(
                &context()?,
                V1,
                media,
                b"{}".to_vec(),
                header(SbomFormat::Cyclonedx, "1.5"),
            )
            .await;
        assert_eq!(result, Err(SbomError::UnsupportedMediaType), "{media}");
    }
    assert!(store.0.lock().map_err(|e| e.to_string())?.is_empty());
    Ok(())
}

#[tokio::test]
async fn parameters_and_case_of_the_media_type_do_not_matter()
-> Result<(), Box<dyn std::error::Error>> {
    let result = sboms(Arc::new(Store::default()), Arc::new(Audit::default()))
        .upload(
            &context()?,
            V1,
            "Application/SPDX+JSON; charset=utf-8",
            b"{}".to_vec(),
            header(SbomFormat::Spdx, "SPDX-2.3"),
        )
        .await;
    assert!(result.is_ok(), "{result:?}");
    Ok(())
}

#[tokio::test]
async fn a_document_that_contradicts_its_media_type_is_unprocessable()
-> Result<(), Box<dyn std::error::Error>> {
    let store = Arc::new(Store::default());
    let result = sboms(store.clone(), Arc::new(Audit::default()))
        .upload(
            &context()?,
            V1,
            SPDX,
            b"{}".to_vec(),
            header(SbomFormat::Cyclonedx, "1.5"),
        )
        .await;
    assert!(matches!(result, Err(SbomError::Invalid(_))), "{result:?}");
    assert!(store.0.lock().map_err(|e| e.to_string())?.is_empty());
    Ok(())
}

#[tokio::test]
async fn spec_versions_outside_the_range_are_unprocessable()
-> Result<(), Box<dyn std::error::Error>> {
    for (media, format, version, ok) in [
        (CYCLONEDX, SbomFormat::Cyclonedx, "1.3", false),
        (CYCLONEDX, SbomFormat::Cyclonedx, "1.4", true),
        (CYCLONEDX, SbomFormat::Cyclonedx, "1.6", true),
        (CYCLONEDX, SbomFormat::Cyclonedx, "1.7", true),
        (CYCLONEDX, SbomFormat::Cyclonedx, "1.8", false),
        (SPDX, SbomFormat::Spdx, "SPDX-2.1", false),
        (SPDX, SbomFormat::Spdx, "SPDX-2.2", true),
        (SPDX, SbomFormat::Spdx, "SPDX-2.3", true),
        (SPDX, SbomFormat::Spdx, "SPDX-3.0", false),
    ] {
        let result = sboms(Arc::new(Store::default()), Arc::new(Audit::default()))
            .upload(
                &context()?,
                V1,
                media,
                b"{}".to_vec(),
                header(format, version),
            )
            .await;
        assert_eq!(result.is_ok(), ok, "{version}: {result:?}");
    }
    Ok(())
}

#[tokio::test]
async fn a_document_without_a_readable_header_is_unprocessable()
-> Result<(), Box<dyn std::error::Error>> {
    let result = sboms(Arc::new(Store::default()), Arc::new(Audit::default()))
        .upload(&context()?, V1, CYCLONEDX, b"nope".to_vec(), |_| {
            Err("not JSON".to_owned())
        })
        .await;
    let Err(SbomError::Invalid(problems)) = result else {
        return Err("expected 422".into());
    };
    assert_eq!(problems[0].message, "not JSON");
    let empty = sboms(Arc::new(Store::default()), Arc::new(Audit::default()))
        .upload(
            &context()?,
            V1,
            CYCLONEDX,
            Vec::new(),
            header(SbomFormat::Cyclonedx, "1.5"),
        )
        .await;
    assert!(matches!(empty, Err(SbomError::Invalid(_))));
    Ok(())
}

#[tokio::test]
async fn an_archived_version_takes_no_uploads() -> Result<(), Box<dyn std::error::Error>> {
    let store = Arc::new(Store::default());
    let result = sboms(store.clone(), Arc::new(Audit::default()))
        .upload(
            &context()?,
            ARCHIVED,
            CYCLONEDX,
            b"{}".to_vec(),
            header(SbomFormat::Cyclonedx, "1.5"),
        )
        .await;
    assert_eq!(result, Err(SbomError::Archived));
    assert!(store.0.lock().map_err(|e| e.to_string())?.is_empty());
    Ok(())
}

#[tokio::test]
async fn reads_of_unknown_ids_and_versions_are_not_found() -> Result<(), Box<dyn std::error::Error>>
{
    let use_case = sboms(Arc::new(Store::default()), Arc::new(Audit::default()));
    let c = context()?;
    assert_eq!(use_case.get(&c, MISSING).await, Err(SbomError::NotFound));
    assert_eq!(use_case.content(&c, "x").await, Err(SbomError::NotFound));
    assert_eq!(
        use_case.list(&c, MISSING, 10, None).await,
        Err(SbomError::NotFound)
    );
    assert_eq!(
        use_case.list(&c, V1, 10, Some((0, "bad".to_owned()))).await,
        Err(SbomError::BadCursor)
    );
    assert_eq!(use_case.list(&c, V1, 10, None).await, Ok(Vec::new()));
    Ok(())
}
