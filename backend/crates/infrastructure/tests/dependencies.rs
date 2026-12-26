//! Dependencies against a real Postgres, as the application role (task T6.2):
//! idempotent manual links, SBOM links that stay, the schema's own checks,
//! listing with filters and paging, and tenant isolation.

mod common;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use diesel::sql_query;
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    dependencies::{
        AddOutcome, Dependencies, DependencyError, DependencyQuery, Source, Target, TargetInput,
    },
    packages::Packages,
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    services::{ServiceRecord, ServiceRepository},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{Role, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgDependencyRepository, PgPackageRepository, PgProjectRepository, PgServiceRepository,
    PgTenantRepository, PgVersionRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    deps: Dependencies,
    acme: AuthContext,
    globex: AuthContext,
    /// Versions 1.0.0, 2.0.0 of "shop" and 1.0.0 of "billing", all in acme.
    shop1: String,
    shop2: String,
    billing1: String,
}

fn actor() -> Actor {
    Actor {
        kind: ActorKind::User,
        id: "u-1".to_owned(),
        display_name: "Release Manager".to_owned(),
    }
}

fn context(tenant: TenantId, name: &str) -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: tenant,
        tenant: TenantName::new(name)?,
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
        api_key_id: None,
    })
}

const AT: u64 = 1_800_000_000_000_000;

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 8,
        connect_timeout: Duration::from_secs(2),
    })?;
    let tenants = PgTenantRepository::new(pool.clone());
    let mut ids = Vec::new();
    for name in ["acme", "globex"] {
        let created = tenants
            .create(&NewTenant {
                name: TenantName::new(name)?,
                display_name: None,
            })
            .await
            .map_err(|e| format!("{e:?}"))?;
        ids.push(created.id);
    }
    let globex = ids.pop().ok_or("no tenant")?;
    let acme = ids.pop().ok_or("no tenant")?;
    let project = PgProjectRepository::new(pool.clone())
        .create(
            &acme,
            ProjectRecord {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: vec!["dev".to_owned()],
                actor: actor(),
                at: UNIX_EPOCH + Duration::from_micros(AT),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .project
        .id;
    let services = PgServiceRepository::new(pool.clone());
    let versions = PgVersionRepository::new(pool.clone());
    let mut made = Vec::new();
    for (service, list) in [("shop", vec!["1.0.0", "2.0.0"]), ("billing", vec!["1.0.0"])] {
        let service = services
            .create(
                &acme,
                ServiceRecord {
                    project_id: project.clone(),
                    name: service.to_owned(),
                    description: None,
                    purl: None,
                    tags: BTreeMap::new(),
                    version_rule: None,
                    actor: actor(),
                    at: UNIX_EPOCH + Duration::from_micros(AT),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?
            .id;
        for version in list {
            made.push(
                versions
                    .create(
                        &acme,
                        VersionRecord {
                            service_id: service.clone(),
                            version: version.to_owned(),
                            sort: sort_key(version),
                            release_notes: None,
                            tags: BTreeMap::new(),
                            actor: actor(),
                            at: UNIX_EPOCH + Duration::from_micros(AT),
                        },
                    )
                    .await
                    .map_err(|e| format!("{e:?}"))?
                    .id,
            );
        }
    }
    let billing1 = made.pop().ok_or("no version")?;
    let shop2 = made.pop().ok_or("no version")?;
    let shop1 = made.pop().ok_or("no version")?;
    Ok(Fixture {
        deps: Dependencies::new(
            Arc::new(PgDependencyRepository::new(pool.clone())),
            Packages::new(Arc::new(PgPackageRepository::new(pool))),
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_micros(AT))),
            Arc::new(TracingAuditLog),
        ),
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        shop1,
        shop2,
        billing1,
        db,
    })
}

fn query() -> DependencyQuery {
    DependencyQuery {
        source: None,
        q: None,
        parent_package_id: None,
        limit: 50,
        after: None,
    }
}

fn package(purl: &str) -> TargetInput {
    TargetInput::Package {
        purl: purl.to_owned(),
    }
}

fn service(id: &str) -> TargetInput {
    TargetInput::ServiceVersion { id: id.to_owned() }
}

async fn add(
    f: &Fixture,
    version: &str,
    target: TargetInput,
) -> Result<(String, AddOutcome), Box<dyn std::error::Error>> {
    let (item, outcome) = f
        .deps
        .add(&f.acme, version, target)
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok((item.id, outcome))
}

#[tokio::test]
async fn the_same_manual_link_twice_is_one_row_even_when_made_at_once() -> TestResult {
    let f = fixture().await?;
    let (a, first) = add(&f, &f.shop1, package("pkg:cargo/serde@1.0.215")).await?;
    let (b, second) = add(&f, &f.shop1, package("pkg:cargo/serde@1.0.215?x=1")).await?;
    assert_eq!((first, second), (AddOutcome::Added, AddOutcome::Already));
    assert_eq!(a, b);
    let calls = (0..8).map(|_| {
        let deps = f.deps.clone();
        let who = f.acme.clone();
        let version = f.shop2.clone();
        let target = service(&f.billing1);
        tokio::spawn(async move { deps.add(&who, &version, target).await })
    });
    let mut ids = std::collections::BTreeSet::new();
    for call in calls {
        let (item, _) = call.await?.map_err(|e| format!("{e:?}"))?;
        ids.insert(item.id);
    }
    assert_eq!(ids.len(), 1);
    f.db.drop().await
}

#[tokio::test]
async fn a_link_shows_its_target_and_children() -> TestResult {
    let f = fixture().await?;
    add(&f, &f.shop2, service(&f.shop1)).await?;
    add(&f, &f.shop1, package("pkg:npm/lodash@4.17.21")).await?;
    let items = f
        .deps
        .list(&f.acme, &f.shop2, query())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].source, Source::Manual);
    assert!(
        items[0].has_children,
        "shop 1.0.0 has a dependency of its own"
    );
    match &items[0].target {
        Target::ServiceVersion {
            id,
            service_name,
            version,
            archived,
            ..
        } => {
            assert_eq!(
                (
                    id.as_str(),
                    service_name.as_str(),
                    version.as_str(),
                    *archived
                ),
                (f.shop1.as_str(), "shop", "1.0.0", false)
            );
        }
        other => return Err(format!("unexpected target {other:?}").into()),
    }
    let packages = f
        .deps
        .list(&f.acme, &f.shop1, query())
        .await
        .map_err(|e| format!("{e:?}"))?;
    match &packages[0].target {
        Target::Package {
            key,
            purl,
            purl_missing,
            name,
            version,
            ..
        } => {
            assert_eq!(key, "pkg:npm/lodash@4.17.21");
            assert_eq!(purl.as_deref(), Some("pkg:npm/lodash@4.17.21"));
            assert!(!purl_missing);
            assert_eq!(
                (name.as_str(), version.as_deref()),
                ("lodash", Some("4.17.21"))
            );
        }
        other => return Err(format!("unexpected target {other:?}").into()),
    }
    assert!(!packages[0].has_children);
    f.db.drop().await
}

#[tokio::test]
async fn list_filters_by_source_and_text_and_pages_by_id() -> TestResult {
    let f = fixture().await?;
    for purl in [
        "pkg:cargo/serde@1.0.215",
        "pkg:cargo/tokio@1.40.0",
        "pkg:npm/lodash@4.17.21",
    ] {
        add(&f, &f.shop1, package(purl)).await?;
    }
    let mut owner = f.db.owner().await?;
    sql_query(format!(
        "WITH f AS (INSERT INTO sbom_files (tenant_id, content, media_type) \
           SELECT tenant_id, 'x'::bytea, 'application/spdx+json' FROM service_versions WHERE id = '{shop}' RETURNING tenant_id, sha256), \
         s AS (INSERT INTO sboms (tenant_id, service_version_id, file_sha256, format, uploaded_by_kind, uploaded_by_id, uploaded_by_name) \
           SELECT tenant_id, '{shop}', sha256, 'spdx', 'user', 'u', 'u' FROM f RETURNING id, tenant_id) \
         INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, sbom_id, created_by_kind, created_by_id, created_by_name) \
         SELECT tenant_id, '{shop}', '{billing}', 'sbom', id, 'user', 'u', 'u' FROM s",
        shop = f.shop1,
        billing = f.billing1
    ))
    .execute(&mut owner)
    .await?;
    let all = f
        .deps
        .list(&f.acme, &f.shop1, query())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(all.len(), 4);
    let sbom = f
        .deps
        .list(
            &f.acme,
            &f.shop1,
            DependencyQuery {
                source: Some(Source::Sbom),
                ..query()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(sbom.len(), 1);
    let found = f
        .deps
        .list(
            &f.acme,
            &f.shop1,
            DependencyQuery {
                q: Some("SERDE".to_owned()),
                ..query()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(found.len(), 1);
    let wild = f
        .deps
        .list(
            &f.acme,
            &f.shop1,
            DependencyQuery {
                q: Some("%".to_owned()),
                ..query()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(wild.is_empty(), "% is text, not a wildcard");
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let page = f
            .deps
            .list(
                &f.acme,
                &f.shop1,
                DependencyQuery {
                    limit: 2,
                    after: after.clone(),
                    ..query()
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        let Some(last) = page.last() else { break };
        after = Some(last.id.clone());
        seen.extend(page.into_iter().map(|d| d.id));
    }
    let mut sorted = seen.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!((seen.len(), seen), (4, sorted));
    f.db.drop().await
}

#[tokio::test]
async fn a_manual_and_an_sbom_link_to_one_target_coexist_and_only_the_manual_one_goes() -> TestResult
{
    let f = fixture().await?;
    let (manual, _) = add(&f, &f.shop1, service(&f.billing1)).await?;
    let mut owner = f.db.owner().await?;
    sql_query(format!(
        "WITH f AS (INSERT INTO sbom_files (tenant_id, content, media_type) \
           SELECT tenant_id, 'x'::bytea, 'application/spdx+json' FROM service_versions WHERE id = '{shop}' RETURNING tenant_id, sha256), \
         s AS (INSERT INTO sboms (tenant_id, service_version_id, file_sha256, format, uploaded_by_kind, uploaded_by_id, uploaded_by_name) \
           SELECT tenant_id, '{shop}', sha256, 'spdx', 'user', 'u', 'u' FROM f RETURNING id, tenant_id) \
         INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, sbom_id, created_by_kind, created_by_id, created_by_name) \
         SELECT tenant_id, '{shop}', '{billing}', 'sbom', id, 'user', 'u', 'u' FROM s",
        shop = f.shop1,
        billing = f.billing1
    ))
    .execute(&mut owner)
    .await?;
    let items = f
        .deps
        .list(&f.acme, &f.shop1, query())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(items.len(), 2);
    let sbom = items
        .iter()
        .find(|d| d.source == Source::Sbom)
        .ok_or("no sbom link")?;
    assert_eq!(
        f.deps.remove(&f.acme, &f.shop1, &sbom.id).await.err(),
        Some(DependencyError::SbomLink)
    );
    f.deps
        .remove(&f.acme, &f.shop1, &manual)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        f.deps
            .list(&f.acme, &f.shop1, query())
            .await
            .map_err(|e| format!("{e:?}"))?
            .len(),
        1
    );
    f.db.drop().await
}

#[tokio::test]
async fn parent_package_is_an_empty_page_for_a_direct_target_and_not_found_otherwise() -> TestResult
{
    let f = fixture().await?;
    add(&f, &f.shop1, package("pkg:npm/lodash@4.17.21")).await?;
    let items = f
        .deps
        .list(&f.acme, &f.shop1, query())
        .await
        .map_err(|e| format!("{e:?}"))?;
    let Target::Package { id, .. } = &items[0].target else {
        return Err("not a package".into());
    };
    let children = f
        .deps
        .list(
            &f.acme,
            &f.shop1,
            DependencyQuery {
                parent_package_id: Some(id.clone()),
                ..query()
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(children.is_empty());
    let elsewhere = f
        .deps
        .list(
            &f.acme,
            &f.shop2,
            DependencyQuery {
                parent_package_id: Some(id.clone()),
                ..query()
            },
        )
        .await;
    assert_eq!(elsewhere.err(), Some(DependencyError::NotFound));
    f.db.drop().await
}

#[tokio::test]
async fn the_schema_refuses_broken_rows() -> TestResult {
    let f = fixture().await?;
    let mut owner = f.db.owner().await?;
    for (name, set) in [
        (
            "two targets",
            "target_package_id = gen_random_uuid(), target_service_version_id = service_version_id",
        ),
        ("no target", "target_service_version_id = NULL"),
        (
            "self link",
            "target_service_version_id = service_version_id",
        ),
        ("sbom without sbom_id", "source = 'sbom'"),
    ] {
        // Start from a valid row and break one thing.
        let result = sql_query(format!(
            "WITH base AS (SELECT tenant_id, id AS v, (SELECT id FROM service_versions WHERE id <> '{}' LIMIT 1) AS t FROM service_versions WHERE id = '{}') \
             INSERT INTO dependencies (tenant_id, service_version_id, target_service_version_id, source, created_by_kind, created_by_id, created_by_name) \
             SELECT tenant_id, v, t, 'manual', 'user', 'u', 'u' FROM base",
            f.shop1, f.shop1
        ))
        .execute(&mut owner)
        .await;
        assert!(result.is_ok(), "{name}: the base row is valid");
        let broken = sql_query(format!(
            "UPDATE dependencies SET {set} WHERE service_version_id = '{}'",
            f.shop1
        ))
        .execute(&mut owner)
        .await;
        assert!(broken.is_err(), "{name} must be refused");
        sql_query("DELETE FROM dependencies")
            .execute(&mut owner)
            .await?;
    }
    f.db.drop().await
}

#[tokio::test]
async fn another_tenant_sees_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    let (id, _) = add(&f, &f.shop1, service(&f.billing1)).await?;
    assert_eq!(
        f.deps.list(&f.globex, &f.shop1, query()).await.err(),
        Some(DependencyError::NotFound)
    );
    assert_eq!(
        f.deps
            .add(&f.globex, &f.shop1, package("pkg:npm/lodash@4.17.21"))
            .await
            .err(),
        Some(DependencyError::NotFound)
    );
    assert_eq!(
        f.deps
            .add(&f.globex, &f.shop1, service(&f.billing1))
            .await
            .err(),
        Some(DependencyError::NotFound)
    );
    assert_eq!(
        f.deps.remove(&f.globex, &f.shop1, &id).await.err(),
        Some(DependencyError::NotFound)
    );
    assert_eq!(
        f.deps
            .list(&f.acme, &f.shop1, query())
            .await
            .map_err(|e| format!("{e:?}"))?
            .len(),
        1
    );
    f.db.drop().await
}
