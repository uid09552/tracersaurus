//! Use-case tests for manual dependencies (task T6.2), against an in-memory store.

use crate::read_only::{ArchivedProjects, Owner, Unreachable};
use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex},
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{PackageIdentity, Role, TenantId, TenantName};

use crate::{
    auth::{AuthContext, AuthMethod},
    dependencies::{
        AddOutcome, Dependencies, DependencyError, DependencyItem, DependencyQuery,
        DependencyRepository, NewTarget, Source, Target, TargetInput,
    },
    packages::{PackageError, PackageRecord, PackageRepository, Packages},
    ports::{AuditEvent, AuditLog, FixedClock},
    projects::Actor,
};

type Fut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const V1: &str = "11111111-1111-4111-8111-111111111111";
const V2: &str = "22222222-2222-4222-8222-222222222222";
const MISSING: &str = "99999999-9999-4999-8999-999999999999";

struct Quiet;

impl AuditLog for Quiet {
    fn record(&self, _: &AuditEvent) {}
}

#[derive(Default)]
struct Rows(Mutex<Vec<DependencyItem>>);

impl ArchivedProjects for Rows {
    fn in_archived_project<'a>(
        &'a self,
        _: &'a TenantId,
        _: Owner<'a>,
    ) -> Fut<'a, Result<bool, Unreachable>> {
        Box::pin(async { Ok(false) })
    }
}

impl DependencyRepository for Rows {
    fn version_exists<'a>(
        &'a self,
        _: &'a TenantId,
        id: &'a str,
    ) -> Fut<'a, Result<bool, DependencyError>> {
        Box::pin(async move { Ok([V1, V2].contains(&id)) })
    }

    fn add<'a>(
        &'a self,
        _: &'a TenantId,
        version: &'a str,
        target: NewTarget,
        actor: Actor,
        at: std::time::SystemTime,
    ) -> Fut<'a, Result<(DependencyItem, AddOutcome), DependencyError>> {
        Box::pin(async move {
            let target = match target {
                NewTarget::PackageId(id) => Target::Package {
                    id,
                    key: "k".to_owned(),
                    purl: None,
                    purl_missing: true,
                    resolved_service_version_id: None,
                    unresolved: false,
                    name: "n".to_owned(),
                    version: None,
                },
                NewTarget::ServiceVersionId(id) => {
                    if ![V1, V2].contains(&id.as_str()) {
                        return Err(DependencyError::NotFound);
                    }
                    Target::ServiceVersion {
                        id,
                        service_id: "s".to_owned(),
                        service_name: "shop".to_owned(),
                        project_id: "p".to_owned(),
                        version: "1.0.0".to_owned(),
                        archived: false,
                    }
                }
            };
            let mut rows = self.0.lock().map_err(|_| DependencyError::Unavailable)?;
            if let Some(found) = rows.iter().find(|r| {
                r.service_version_id == version && r.source == Source::Manual && r.target == target
            }) {
                return Ok((found.clone(), AddOutcome::Already));
            }
            let item = DependencyItem {
                id: format!("{:08}-0000-4000-8000-000000000000", rows.len() + 1),
                service_version_id: version.to_owned(),
                target,
                source: Source::Manual,
                sbom_id: None,
                has_children: false,
                created_at: at,
                created_by: actor,
            };
            rows.push(item.clone());
            Ok((item, AddOutcome::Added))
        })
    }

    fn list<'a>(
        &'a self,
        _: &'a TenantId,
        version: &'a str,
        _: &'a DependencyQuery,
    ) -> Fut<'a, Result<Vec<DependencyItem>, DependencyError>> {
        Box::pin(async move {
            let rows = self.0.lock().map_err(|_| DependencyError::Unavailable)?;
            Ok(rows
                .iter()
                .filter(|r| r.service_version_id == version)
                .cloned()
                .collect())
        })
    }

    fn remove<'a>(
        &'a self,
        _: &'a TenantId,
        version: &'a str,
        id: &'a str,
    ) -> Fut<'a, Result<(), DependencyError>> {
        Box::pin(async move {
            let mut rows = self.0.lock().map_err(|_| DependencyError::Unavailable)?;
            let at = rows
                .iter()
                .position(|r| r.id == id && r.service_version_id == version)
                .ok_or(DependencyError::NotFound)?;
            if rows[at].source == Source::Sbom {
                return Err(DependencyError::SbomLink);
            }
            rows.remove(at);
            Ok(())
        })
    }
}

#[derive(Default)]
struct PackageRows(Mutex<HashMap<String, String>>);

impl PackageRepository for PackageRows {
    fn find_or_create<'a>(
        &'a self,
        _: &'a TenantId,
        identity: &'a PackageIdentity,
    ) -> Fut<'a, Result<PackageRecord, PackageError>> {
        Box::pin(async move {
            let mut rows = self.0.lock().map_err(|_| PackageError::Unavailable)?;
            let next = rows.len() + 1;
            let id = rows
                .entry(identity.key.clone())
                .or_insert_with(|| format!("{next:08}-aaaa-4aaa-8aaa-aaaaaaaaaaaa"))
                .clone();
            Ok(PackageRecord {
                id,
                identity: identity.clone(),
            })
        })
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

fn dependencies(rows: Arc<Rows>) -> Dependencies {
    Dependencies::new(
        rows,
        Packages::new(Arc::new(PackageRows::default())),
        Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000))),
        Arc::new(Quiet),
    )
}

fn package(purl: &str) -> TargetInput {
    TargetInput::Package {
        purl: purl.to_owned(),
    }
}

fn pointers(error: DependencyError) -> BTreeSet<String> {
    match error {
        DependencyError::Invalid(problems) => problems.into_iter().map(|p| p.pointer).collect(),
        _ => BTreeSet::new(),
    }
}

#[tokio::test]
async fn a_package_is_linked_once_and_the_second_call_returns_the_same_link()
-> Result<(), Box<dyn std::error::Error>> {
    let who = context()?;
    let deps = dependencies(Arc::default());
    let (a, first) = deps
        .add(&who, V1, package("pkg:cargo/serde@1.0.215"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let (b, second) = deps
        .add(&who, V1, package("pkg:cargo/serde@1.0.215?x=1"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((first, second), (AddOutcome::Added, AddOutcome::Already));
    assert_eq!(a.id, b.id);
    Ok(())
}

#[tokio::test]
async fn a_service_version_can_be_linked_and_a_missing_one_is_not_found()
-> Result<(), Box<dyn std::error::Error>> {
    let who = context()?;
    let deps = dependencies(Arc::default());
    let (item, outcome) = deps
        .add(&who, V1, TargetInput::ServiceVersion { id: V2.to_owned() })
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(outcome, AddOutcome::Added);
    assert!(matches!(item.target, Target::ServiceVersion { .. }));
    let missing = deps
        .add(
            &who,
            V1,
            TargetInput::ServiceVersion {
                id: MISSING.to_owned(),
            },
        )
        .await;
    assert_eq!(missing.err(), Some(DependencyError::NotFound));
    let no_version = deps
        .add(&who, MISSING, package("pkg:cargo/serde@1.0.215"))
        .await;
    assert_eq!(no_version.err(), Some(DependencyError::NotFound));
    Ok(())
}

#[tokio::test]
async fn bad_targets_are_unprocessable() -> Result<(), Box<dyn std::error::Error>> {
    let who = context()?;
    let deps = dependencies(Arc::default());
    for (target, pointer) in [
        (
            TargetInput::ServiceVersion { id: V1.to_owned() },
            "/target/serviceVersionId",
        ),
        (
            TargetInput::ServiceVersion {
                id: "nope".to_owned(),
            },
            "/target/serviceVersionId",
        ),
        (package("pkg:cargo/serde"), "/target/purl"),
        (package("pkg:pypi/team/requests@2.31.0"), "/target/purl"),
        (package("not a purl"), "/target/purl"),
    ] {
        let error = deps.add(&who, V1, target).await.err().ok_or("accepted")?;
        assert!(pointers(error).contains(pointer), "{pointer}");
    }
    Ok(())
}

#[tokio::test]
async fn a_manual_link_is_removed_and_an_unknown_one_is_not_found()
-> Result<(), Box<dyn std::error::Error>> {
    let who = context()?;
    let deps = dependencies(Arc::default());
    let (item, _) = deps
        .add(&who, V1, package("pkg:cargo/serde@1.0.215"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        deps.remove(&who, V2, &item.id).await.err(),
        Some(DependencyError::NotFound)
    );
    deps.remove(&who, V1, &item.id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        deps.remove(&who, V1, &item.id).await.err(),
        Some(DependencyError::NotFound)
    );
    assert_eq!(
        deps.remove(&who, V1, "nope").await.err(),
        Some(DependencyError::NotFound)
    );
    Ok(())
}

#[tokio::test]
async fn an_sbom_link_cannot_be_removed() -> Result<(), Box<dyn std::error::Error>> {
    let who = context()?;
    let rows = Arc::new(Rows::default());
    let deps = dependencies(rows.clone());
    let (mut item, _) = deps
        .add(&who, V1, package("pkg:cargo/serde@1.0.215"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    item.source = Source::Sbom;
    item.sbom_id = Some(MISSING.to_owned());
    *rows.0.lock().map_err(|_| "lock")? = vec![item.clone()];
    assert_eq!(
        deps.remove(&who, V1, &item.id).await.err(),
        Some(DependencyError::SbomLink)
    );
    Ok(())
}

#[tokio::test]
async fn list_checks_its_ids() -> Result<(), Box<dyn std::error::Error>> {
    let who = context()?;
    let deps = dependencies(Arc::default());
    let query = |parent: Option<&str>, after: Option<&str>| DependencyQuery {
        source: None,
        q: None,
        parent_package_id: parent.map(str::to_owned),
        limit: 50,
        after: after.map(str::to_owned),
    };
    assert_eq!(
        deps.list(&who, "x", query(None, None)).await.err(),
        Some(DependencyError::NotFound)
    );
    assert_eq!(
        deps.list(&who, V1, query(Some("x"), None)).await.err(),
        Some(DependencyError::NotFound)
    );
    assert_eq!(
        deps.list(&who, V1, query(None, Some("x"))).await.err(),
        Some(DependencyError::BadCursor)
    );
    assert!(deps.list(&who, V1, query(None, None)).await.is_ok());
    Ok(())
}
