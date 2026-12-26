//! SBOM upload against a real Postgres, as the application role (task T7.1,
//! REQ-SBOM-001, 003, 004, 006): dedupe by SHA-256, revisions and `current`,
//! immutable files, constraints, concurrency and tenant isolation.

mod common;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    sboms::{
        CYCLONEDX, NewSbom, SbomError, SbomFormat, SbomHeader, SbomRepository, SbomStatus, Sboms,
        StoreOutcome,
    },
    services::{ServiceRecord, ServiceRepository},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{Role, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgSbomRepository, PgServiceRepository, PgTenantRepository,
    PgVersionRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const AT: u64 = 1_800_000_000_000_000;

struct Fixture {
    db: TestDb,
    sboms: Sboms,
    repository: Arc<PgSbomRepository>,
    acme: AuthContext,
    globex: AuthContext,
    v1: String,
    v2: String,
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

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 16,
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
    let at = UNIX_EPOCH + Duration::from_micros(AT);
    let project = PgProjectRepository::new(pool.clone())
        .create(
            &acme,
            ProjectRecord {
                name: "shop".to_owned(),
                description: None,
                labels: vec![],
                stages: vec!["dev".to_owned()],
                actor: actor(),
                at,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .project
        .id;
    let service = PgServiceRepository::new(pool.clone())
        .create(
            &acme,
            ServiceRecord {
                project_id: project,
                name: "shop".to_owned(),
                description: None,
                purl: None,
                tags: BTreeMap::new(),
                version_rule: None,
                actor: actor(),
                at,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .id;
    let versions = PgVersionRepository::new(pool.clone());
    let mut made = Vec::new();
    for version in ["1.0.0", "2.0.0"] {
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
                        at,
                    },
                )
                .await
                .map_err(|e| format!("{e:?}"))?
                .id,
        );
    }
    let v2 = made.pop().ok_or("no version")?;
    let v1 = made.pop().ok_or("no version")?;
    let repository = Arc::new(PgSbomRepository::new(pool));
    Ok(Fixture {
        sboms: Sboms::new(repository.clone(), Arc::new(TracingAuditLog)),
        repository,
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        v1,
        v2,
        db,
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

impl Fixture {
    async fn upload(
        &self,
        context: &AuthContext,
        version: &str,
        bytes: &[u8],
    ) -> Result<(tracersaurus_application::sboms::SbomItem, StoreOutcome), SbomError> {
        self.sboms
            .upload(
                context,
                version,
                CYCLONEDX,
                bytes.to_vec(),
                header(SbomFormat::Cyclonedx, "1.5"),
            )
            .await
    }

    /// What the worker will do (T7.2): mark a revision parsed, current.
    async fn parse(&self, id: &str, count: i32) -> TestResult {
        let mut owner = self.db.owner().await?;
        sql_query(format!(
            "UPDATE sboms SET current = false WHERE current AND service_version_id = \
             (SELECT service_version_id FROM sboms WHERE id = '{id}')"
        ))
        .execute(&mut owner)
        .await?;
        sql_query(format!(
            "UPDATE sboms SET status = 'parsed', component_count = {count}, current = true WHERE id = '{id}'"
        ))
        .execute(&mut owner)
        .await?;
        Ok(())
    }
}

/// Real documents: an earlier file that becomes current again is parsed once more.
const FILE_A: &str = r#"{"bomFormat":"CycloneDX","specVersion":"1.5","components":[
  {"type":"library","name":"a","version":"1"},{"type":"library","name":"b","version":"1"},
  {"type":"library","name":"c","version":"1"}]}"#;
const FILE_B: &str = r#"{"bomFormat":"CycloneDX","specVersion":"1.5","components":[
  {"type":"library","name":"d","version":"1"}]}"#;

#[derive(QueryableByName)]
struct Text1 {
    #[diesel(sql_type = Text)]
    value: String,
}

async fn scalar(f: &Fixture, sql: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut owner = f.db.owner().await?;
    let rows: Vec<Text1> = sql_query(format!("SELECT ({sql})::text AS value"))
        .load(&mut owner)
        .await?;
    Ok(rows.into_iter().next().ok_or("no row")?.value)
}

#[tokio::test]
async fn a_new_file_is_a_pending_revision_and_the_same_bytes_again_change_nothing() -> TestResult {
    let f = fixture().await?;
    let (first, outcome) = f
        .upload(&f.acme, &f.v1, b"{\"a\":1}")
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(outcome, StoreOutcome::Created);
    assert_eq!(first.status, SbomStatus::Pending);
    assert!(!first.current);
    assert_eq!(first.size_bytes, 7);
    assert_eq!(first.sha256.len(), 64);
    assert_eq!(first.format, SbomFormat::Cyclonedx);
    assert_eq!(first.spec_version.as_deref(), Some("1.5"));
    let (again, outcome) = f
        .upload(&f.acme, &f.v1, b"{\"a\":1}")
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(outcome, StoreOutcome::Existing);
    assert_eq!(again.id, first.id);
    assert_eq!(scalar(&f, "SELECT count(*) FROM sboms").await?, "1");
    assert_eq!(scalar(&f, "SELECT count(*) FROM sbom_files").await?, "1");
    f.db.drop().await
}

#[tokio::test]
async fn the_sha256_is_the_hash_of_the_bytes() -> TestResult {
    let f = fixture().await?;
    let (item, _) = f
        .upload(&f.acme, &f.v1, b"abc")
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        item.sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    f.db.drop().await
}

#[tokio::test]
async fn a_changed_file_adds_a_revision_and_an_earlier_file_again_becomes_current() -> TestResult {
    let f = fixture().await?;
    let (a, _) = f
        .upload(&f.acme, &f.v1, FILE_A.as_bytes())
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.parse(&a.id, 3).await?;
    let (b, outcome) = f
        .upload(&f.acme, &f.v1, FILE_B.as_bytes())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(outcome, StoreOutcome::Created);
    assert_ne!(a.id, b.id);
    // The new revision is pending; the old one stays current.
    let a_now = f
        .sboms
        .get(&f.acme, &a.id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(a_now.current);
    f.parse(&b.id, 5).await?;
    // The bytes of the first file again: a new current revision, history grows.
    let (c, outcome) = f
        .upload(&f.acme, &f.v1, FILE_A.as_bytes())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(outcome, StoreOutcome::Created);
    assert!(c.current);
    assert_eq!(c.status, SbomStatus::Parsed);
    assert_eq!(c.component_count, Some(3));
    assert_ne!(c.id, a.id);
    let list = f
        .sboms
        .list(&f.acme, &f.v1, 10, None)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(list.len(), 3);
    assert_eq!(list.iter().filter(|s| s.current).count(), 1);
    assert_eq!(list[0].id, c.id);
    // And the current one again is a no-op.
    let (same, outcome) = f
        .upload(&f.acme, &f.v1, FILE_A.as_bytes())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(outcome, StoreOutcome::Existing);
    assert_eq!(same.id, c.id);
    assert_eq!(scalar(&f, "SELECT count(*) FROM sbom_files").await?, "2");
    f.db.drop().await
}

#[tokio::test]
async fn the_same_bytes_in_another_version_are_a_revision_of_that_version() -> TestResult {
    let f = fixture().await?;
    let (a, _) = f
        .upload(&f.acme, &f.v1, b"{\"a\":1}")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let (b, outcome) = f
        .upload(&f.acme, &f.v2, b"{\"a\":1}")
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(outcome, StoreOutcome::Created);
    assert_ne!(a.id, b.id);
    assert_eq!(b.service_version_id, f.v2);
    assert_eq!(scalar(&f, "SELECT count(*) FROM sbom_files").await?, "1");
    f.db.drop().await
}

#[tokio::test]
async fn tenants_never_share_files_or_see_each_others_sboms() -> TestResult {
    let f = fixture().await?;
    let (a, _) = f
        .upload(&f.acme, &f.v1, b"{\"a\":1}")
        .await
        .map_err(|e| format!("{e:?}"))?;
    // Another tenant cannot upload to, list, read or download acme's.
    assert_eq!(
        f.upload(&f.globex, &f.v1, b"{}").await.map(|_| ()),
        Err(SbomError::NotFound)
    );
    assert_eq!(
        f.sboms.list(&f.globex, &f.v1, 10, None).await,
        Err(SbomError::NotFound)
    );
    assert_eq!(
        f.sboms.get(&f.globex, &a.id).await,
        Err(SbomError::NotFound)
    );
    assert_eq!(
        f.sboms.content(&f.globex, &a.id).await,
        Err(SbomError::NotFound)
    );
    let content = f
        .sboms
        .content(&f.acme, &a.id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(content.bytes, b"{\"a\":1}");
    assert_eq!(content.media_type, CYCLONEDX);
    assert_eq!(content.sha256, a.sha256);
    f.db.drop().await
}

#[tokio::test]
async fn list_pages_newest_first() -> TestResult {
    let f = fixture().await?;
    let mut ids = Vec::new();
    for n in 0..5 {
        let body = format!("{{\"n\":{n}}}");
        ids.push(
            f.upload(&f.acme, &f.v1, body.as_bytes())
                .await
                .map_err(|e| format!("{e:?}"))?
                .0
                .id,
        );
    }
    let mut seen = Vec::new();
    let mut after = None;
    loop {
        let page = f
            .sboms
            .list(&f.acme, &f.v1, 2, after.clone())
            .await
            .map_err(|e| format!("{e:?}"))?;
        let Some(last) = page.last() else { break };
        let micros = last
            .uploaded_at
            .duration_since(UNIX_EPOCH)?
            .as_micros()
            .try_into()?;
        after = Some((micros, last.id.clone()));
        let done = page.len() < 2;
        seen.extend(page.into_iter().map(|s| s.id));
        if done {
            break;
        }
    }
    ids.reverse();
    assert_eq!(seen, ids);
    f.db.drop().await
}

#[tokio::test]
async fn eight_uploads_of_one_file_make_one_file_and_one_revision() -> TestResult {
    let f = fixture().await?;
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let repository = f.repository.clone();
        let tenant = f.acme.tenant_id.clone();
        let version = f.v1.clone();
        tasks.push(tokio::spawn(async move {
            repository
                .store(
                    &tenant,
                    &version,
                    NewSbom {
                        bytes: b"{\"same\":true}".to_vec(),
                        header: SbomHeader {
                            format: SbomFormat::Cyclonedx,
                            spec_version: "1.5".to_owned(),
                        },
                    },
                    actor(),
                )
                .await
        }));
    }
    let mut created = 0;
    let mut ids = std::collections::BTreeSet::new();
    for task in tasks {
        let (item, outcome) = task.await?.map_err(|e| format!("{e:?}"))?;
        created += usize::from(outcome == StoreOutcome::Created);
        ids.insert(item.id);
    }
    assert_eq!((created, ids.len()), (1, 1));
    assert_eq!(scalar(&f, "SELECT count(*) FROM sboms").await?, "1");
    assert_eq!(scalar(&f, "SELECT count(*) FROM sbom_files").await?, "1");
    f.db.drop().await
}

#[tokio::test]
async fn the_schema_refuses_broken_rows_and_changes_to_files() -> TestResult {
    let f = fixture().await?;
    let (a, _) = f
        .upload(&f.acme, &f.v1, b"{\"a\":1}")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let (b, _) = f
        .upload(&f.acme, &f.v1, b"{\"b\":2}")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let mut owner = f.db.owner().await?;
    for (what, sql) in [
        (
            "failed without error",
            format!("UPDATE sboms SET status = 'failed' WHERE id = '{}'", a.id),
        ),
        (
            "error while pending",
            format!("UPDATE sboms SET error = '{{}}' WHERE id = '{}'", a.id),
        ),
        (
            "current but pending",
            format!("UPDATE sboms SET current = true WHERE id = '{}'", a.id),
        ),
        (
            "update a file",
            "UPDATE sbom_files SET media_type = 'application/spdx+json'".to_owned(),
        ),
        ("delete a file", "DELETE FROM sbom_files".to_owned()),
        (
            "empty file",
            format!(
                "INSERT INTO sbom_files (tenant_id, content, media_type) SELECT tenant_id, ''::bytea, 'application/spdx+json' FROM sboms WHERE id = '{}'",
                a.id
            ),
        ),
        (
            "big file",
            format!(
                "INSERT INTO sbom_files (tenant_id, content, media_type) SELECT tenant_id, repeat('x', 10485761)::bytea, 'application/spdx+json' FROM sboms WHERE id = '{}'",
                a.id
            ),
        ),
        (
            "other media type",
            format!(
                "INSERT INTO sbom_files (tenant_id, content, media_type) SELECT tenant_id, 'x'::bytea, 'text/plain' FROM sboms WHERE id = '{}'",
                a.id
            ),
        ),
    ] {
        assert!(sql_query(sql).execute(&mut owner).await.is_err(), "{what}");
    }
    // Two current revisions of one version are refused.
    f.parse(&a.id, 1).await?;
    let second = sql_query(format!(
        "UPDATE sboms SET status = 'parsed', current = true WHERE id = '{}'",
        b.id
    ))
    .execute(&mut owner)
    .await;
    assert!(second.is_err(), "two current revisions");
    f.db.drop().await
}

#[tokio::test]
async fn unknown_versions_are_none_and_archived_ones_say_so() -> TestResult {
    let f = fixture().await?;
    let missing = "99999999-9999-4999-8999-999999999999";
    assert_eq!(
        f.repository.version_state(&f.acme.tenant_id, missing).await,
        Ok(None)
    );
    assert_eq!(
        f.repository.version_state(&f.globex.tenant_id, &f.v1).await,
        Ok(None)
    );
    assert_eq!(
        f.repository.version_state(&f.acme.tenant_id, &f.v1).await,
        Ok(Some(false))
    );
    let mut owner = f.db.owner().await?;
    sql_query(format!(
        "UPDATE service_versions SET archived = true WHERE id = '{}'",
        f.v2
    ))
    .execute(&mut owner)
    .await?;
    assert_eq!(
        f.repository.version_state(&f.acme.tenant_id, &f.v2).await,
        Ok(Some(true))
    );
    assert_eq!(
        f.upload(&f.acme, &f.v2, b"{}").await.map(|_| ()),
        Err(SbomError::Archived)
    );
    assert_eq!(scalar(&f, "SELECT count(*) FROM sboms").await?, "0");
    f.db.drop().await
}
