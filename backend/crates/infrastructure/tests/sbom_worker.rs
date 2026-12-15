//! The SBOM worker against a real Postgres (tasks T7.2 and T7.3): the job is
//! queued with the upload, parsing fills packages, dependencies and edges,
//! failures are typed, two workers never take one job, and tenants stay apart.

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
    dependencies::{DependencyError, DependencyQuery, DependencyRepository, Target},
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    sboms::{CYCLONEDX, SPDX, SbomFormat, SbomHeader, Sboms, StoreOutcome},
    services::{ServiceRecord, ServiceRepository},
    tenants::{NewTenant, TenantRepository},
    versions::{VersionRecord, VersionRepository},
};
use tracersaurus_domain::{Role, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgDependencyRepository, PgProjectRepository, PgSbomRepository, PgServiceRepository,
    PgTenantRepository, PgVersionRepository, SbomWorker, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const AT: u64 = 1_800_000_000_000_000;

struct Fixture {
    db: TestDb,
    sboms: Sboms,
    deps: PgDependencyRepository,
    worker: SbomWorker,
    other_worker: SbomWorker,
    acme: AuthContext,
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
    ids.pop();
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
    // The worker's login role is a member of the group role that may claim jobs of every tenant.
    let mut owner = db.owner().await?;
    sql_query(format!("GRANT tracersaurus_worker TO app_{}", db.name))
        .execute(&mut owner)
        .await?;
    let repository = Arc::new(PgSbomRepository::new(pool.clone()));
    Ok(Fixture {
        sboms: Sboms::new(repository, Arc::new(TracingAuditLog)),
        deps: PgDependencyRepository::new(pool.clone()),
        worker: SbomWorker::new(pool.clone()),
        other_worker: SbomWorker::new(pool),
        acme: context(acme, "acme")?,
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

const BOM: &str = r#"{
  "bomFormat": "CycloneDX", "specVersion": "1.5",
  "metadata": { "component": { "bom-ref": "app", "type": "application", "name": "shop", "version": "1.0.0" } },
  "components": [
    { "bom-ref": "a", "type": "library", "name": "lodash", "version": "4.17.21", "purl": "pkg:npm/lodash@4.17.21", "licenses": [ { "license": { "id": "MIT" } } ] },
    { "bom-ref": "b", "type": "library", "name": "left-pad", "version": "1.3.0", "purl": "pkg:npm/left-pad@1.3.0", "licenses": [ { "license": { "id": "Apache-2.0" } } ] },
    { "bom-ref": "c", "type": "library", "name": "nopurl", "version": "1" }
  ],
  "dependencies": [
    { "ref": "app", "dependsOn": ["a", "c"] },
    { "ref": "a", "dependsOn": ["b"] }
  ]
}"#;

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = diesel::sql_types::BigInt)]
    n: i64,
}

#[derive(QueryableByName)]
struct One {
    #[diesel(sql_type = Text)]
    v: String,
}

impl Fixture {
    async fn upload(
        &self,
        context: &AuthContext,
        version: &str,
        bytes: &[u8],
    ) -> Result<(tracersaurus_application::sboms::SbomItem, StoreOutcome), Box<dyn std::error::Error>>
    {
        self.sboms
            .upload(
                context,
                version,
                CYCLONEDX,
                bytes.to_vec(),
                header(SbomFormat::Cyclonedx, "1.5"),
            )
            .await
            .map_err(|e| format!("{e:?}").into())
    }

    async fn count(&self, sql: &str) -> Result<i64, Box<dyn std::error::Error>> {
        let mut owner = self.db.owner().await?;
        let rows: Vec<Count> = sql_query(format!("SELECT count(*) AS n FROM ({sql}) t"))
            .load(&mut owner)
            .await?;
        Ok(rows.first().map_or(0, |r| r.n))
    }

    async fn text(&self, sql: &str) -> Result<String, Box<dyn std::error::Error>> {
        let mut owner = self.db.owner().await?;
        let rows: Vec<One> = sql_query(sql).load(&mut owner).await?;
        Ok(rows.into_iter().next().map(|r| r.v).unwrap_or_default())
    }
}

#[tokio::test]
async fn an_upload_queues_a_job_and_the_worker_parses_it() -> TestResult {
    let f = fixture().await?;
    let (item, _) = f.upload(&f.acme, &f.v1, BOM.as_bytes()).await?;
    assert_eq!(
        f.count("SELECT 1 FROM jobs WHERE status = 'queued'")
            .await?,
        1
    );
    assert_eq!(
        f.text(&format!(
            "SELECT status AS v FROM sboms WHERE id = '{}'",
            item.id
        ))
        .await?,
        "pending"
    );

    assert!(f.worker.run_once().await?);
    assert!(!f.worker.run_once().await?, "the queue is empty now");

    assert_eq!(
        f.text(&format!(
            "SELECT status AS v FROM sboms WHERE id = '{}'",
            item.id
        ))
        .await?,
        "parsed"
    );
    assert_eq!(
        f.text(&format!(
            "SELECT component_count::text AS v FROM sboms WHERE id = '{}'",
            item.id
        ))
        .await?,
        "3"
    );
    assert_eq!(
        f.text(&format!(
            "SELECT current::text AS v FROM sboms WHERE id = '{}'",
            item.id
        ))
        .await?,
        "true"
    );
    assert_eq!(f.count("SELECT 1 FROM packages").await?, 3);
    // lodash and the package without a purl are direct; left-pad is lodash's child.
    assert_eq!(
        f.count("SELECT 1 FROM dependencies WHERE source = 'sbom'")
            .await?,
        2
    );
    assert_eq!(f.count("SELECT 1 FROM package_edges").await?, 1);
    assert_eq!(f.text("SELECT status AS v FROM jobs").await?, "done");
    // The distinct declared licenses of the revision, sorted.
    assert_eq!(
        f.text(&format!(
            "SELECT array_to_string(licenses, ',') AS v FROM sboms WHERE id = '{}'",
            item.id
        ))
        .await?,
        "Apache-2.0,MIT"
    );
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn a_second_revision_replaces_the_first_result() -> TestResult {
    let f = fixture().await?;
    f.upload(&f.acme, &f.v1, BOM.as_bytes()).await?;
    f.worker.run_once().await?;
    let smaller = BOM.replace(
        r#"{ "ref": "a", "dependsOn": ["b"] }"#,
        r#"{ "ref": "a", "dependsOn": [] }"#,
    );
    let (second, _) = f.upload(&f.acme, &f.v1, smaller.as_bytes()).await?;
    f.worker.run_once().await?;

    assert_eq!(f.count("SELECT 1 FROM sboms WHERE current").await?, 1);
    assert_eq!(
        f.text(&format!(
            "SELECT current::text AS v FROM sboms WHERE id = '{}'",
            second.id
        ))
        .await?,
        "true"
    );
    assert_eq!(f.count("SELECT 1 FROM package_edges").await?, 0);
    assert_eq!(
        f.count("SELECT 1 FROM dependencies WHERE source = 'sbom'")
            .await?,
        2
    );
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn an_invalid_document_fails_the_revision_not_the_worker() -> TestResult {
    let f = fixture().await?;
    let (item, _) = f
        .upload(
            &f.acme,
            &f.v1,
            br#"{ "bomFormat": "CycloneDX", "specVersion": "1.3" }"#,
        )
        .await?;
    assert!(f.worker.run_once().await?);
    assert_eq!(
        f.text(&format!(
            "SELECT status AS v FROM sboms WHERE id = '{}'",
            item.id
        ))
        .await?,
        "failed"
    );
    assert_eq!(
        f.text(&format!(
            "SELECT error->>'title' AS v FROM sboms WHERE id = '{}'",
            item.id
        ))
        .await?,
        "The SBOM is not supported"
    );
    assert_eq!(f.text("SELECT status AS v FROM jobs").await?, "done");
    assert_eq!(
        f.count("SELECT 1 FROM dependencies WHERE source = 'sbom'")
            .await?,
        0
    );
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn two_workers_never_take_one_job() -> TestResult {
    let f = fixture().await?;
    for (i, version) in [&f.v1, &f.v2].into_iter().enumerate() {
        let doc = BOM.replace("shop", &format!("shop{i}"));
        f.upload(&f.acme, version, doc.as_bytes()).await?;
    }
    let (a, b) = tokio::join!(f.worker.claim(), f.other_worker.claim());
    let (a, b) = (a?.ok_or("no job")?, b?.ok_or("no job")?);
    assert_ne!(a.id, b.id);
    assert!(f.worker.claim().await?.is_none(), "both jobs are leased");
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn a_lapsed_lease_is_claimed_again() -> TestResult {
    let f = fixture().await?;
    f.upload(&f.acme, &f.v1, BOM.as_bytes()).await?;
    let first = f.worker.claim().await?.ok_or("no job")?;
    assert_eq!(first.attempts, 1);
    assert!(f.other_worker.claim().await?.is_none());
    let mut owner = f.db.owner().await?;
    sql_query("UPDATE jobs SET locked_until = now() - interval '1 second'")
        .execute(&mut owner)
        .await?;
    let second = f
        .other_worker
        .claim()
        .await?
        .ok_or("lease not taken over")?;
    assert_eq!(second.id, first.id);
    assert_eq!(second.attempts, 2);
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn only_a_worker_role_sees_jobs_of_every_tenant() -> TestResult {
    let f = fixture().await?;
    f.upload(&f.acme, &f.v1, BOM.as_bytes()).await?;
    // An application connection without the worker role sees no job outside a tenant transaction.
    let plain = TestDb::create().await?;
    db::migrate(&plain.url).await?;
    let pool = db::pool(&DbSettings {
        url: plain.app_url().await?,
        pool_size: 2,
        connect_timeout: Duration::from_secs(2),
    })?;
    assert!(SbomWorker::new(pool).claim().await?.is_none());
    plain.drop().await?;
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn an_spdx_revision_is_parsed_too() -> TestResult {
    let f = fixture().await?;
    let doc = r#"{ "spdxVersion": "SPDX-2.3", "packages": [
      { "SPDXID": "SPDXRef-app", "name": "shop", "versionInfo": "1.0.0" },
      { "SPDXID": "SPDXRef-a", "name": "lodash", "versionInfo": "4.17.21",
        "externalRefs": [ { "referenceType": "purl", "referenceLocator": "pkg:npm/lodash@4.17.21" } ] } ],
      "relationships": [
        { "spdxElementId": "SPDXRef-DOCUMENT", "relationshipType": "DESCRIBES", "relatedSpdxElement": "SPDXRef-app" },
        { "spdxElementId": "SPDXRef-app", "relationshipType": "DEPENDS_ON", "relatedSpdxElement": "SPDXRef-a" } ] }"#;
    let item = f
        .sboms
        .upload(
            &f.acme,
            &f.v1,
            SPDX,
            doc.as_bytes().to_vec(),
            header(SbomFormat::Spdx, "SPDX-2.3"),
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .0;
    assert!(f.worker.run_once().await?);
    assert_eq!(
        f.text(&format!(
            "SELECT status AS v FROM sboms WHERE id = '{}'",
            item.id
        ))
        .await?,
        "parsed"
    );
    assert_eq!(
        f.count("SELECT 1 FROM dependencies WHERE source = 'sbom'")
            .await?,
        1
    );
    f.db.drop().await?;
    Ok(())
}

fn everything() -> DependencyQuery {
    DependencyQuery {
        source: None,
        q: None,
        parent_package_id: None,
        limit: 50,
        after: None,
    }
}

#[tokio::test]
async fn the_packages_below_a_package_come_from_the_sbom_edges() -> TestResult {
    let f = fixture().await?;
    let tenant = f.acme.tenant_id.clone();
    f.upload(&f.acme, &f.v1, BOM.as_bytes()).await?;
    assert!(f.worker.run_once().await?);

    let direct = f
        .deps
        .list(&tenant, &f.v1, &everything())
        .await
        .map_err(|e| format!("{e:?}"))?;
    let mut lodash = None;
    for item in &direct {
        if let Target::Package { id, name, .. } = &item.target {
            // Only lodash has a package below it.
            assert_eq!(item.has_children, name == "lodash", "{name}");
            if name == "lodash" {
                lodash = Some(id.clone());
            }
        }
    }
    let lodash = lodash.ok_or("lodash is not a direct dependency")?;

    let below = |parent: String, after: Option<String>| DependencyQuery {
        parent_package_id: Some(parent),
        after,
        ..everything()
    };
    let children = f
        .deps
        .list(&tenant, &f.v1, &below(lodash.clone(), None))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(children.len(), 1);
    let child = &children[0];
    let Target::Package {
        id: child_id, name, ..
    } = &child.target
    else {
        return Err("not a package".into());
    };
    assert_eq!(name, "left-pad");
    assert_eq!(child.source.as_str(), "sbom");
    assert!(child.sbom_id.is_some());
    assert!(!child.has_children);
    assert_eq!(child.service_version_id, f.v1);

    // A transitive package is a valid parent too; it has no children here.
    let none = f
        .deps
        .list(&tenant, &f.v1, &below(child_id.clone(), None))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(none.is_empty());
    // Paging past the only child gives an empty page.
    let rest = f
        .deps
        .list(
            &tenant,
            &f.v1,
            &below(lodash.clone(), Some(child.id.clone())),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(rest.is_empty());
    // The same package under another version is unknown there.
    let elsewhere = f.deps.list(&tenant, &f.v2, &below(lodash, None)).await;
    assert_eq!(elsewhere.err(), Some(DependencyError::NotFound));
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn a_failing_job_backs_off_and_ends_failed_after_its_attempts() -> TestResult {
    let f = fixture().await?;
    let mut owner = f.db.owner().await?;
    // A payload that is no UUID makes every attempt fail with a database error.
    sql_query(format!(
        "INSERT INTO jobs (tenant_id, kind, payload, max_attempts) \
         VALUES ('{}', 'parse_sbom', '{{\"sbomId\": \"not-a-uuid\"}}', 2)",
        f.acme.tenant_id
    ))
    .execute(&mut owner)
    .await?;

    // First attempt: back to the queue, due later, with the error noted.
    assert!(f.worker.run_once().await?);
    assert_eq!(f.text("SELECT status AS v FROM jobs").await?, "queued");
    assert_eq!(f.text("SELECT attempts::text AS v FROM jobs").await?, "1");
    assert_eq!(
        f.text("SELECT last_error AS v FROM jobs").await?,
        "database error"
    );
    assert_eq!(
        f.text("SELECT (run_after > now() + interval '20 seconds' AND run_after <= now() + interval '40 seconds')::text AS v FROM jobs")
            .await?,
        "true",
        "the first back-off is 30 seconds"
    );
    assert!(!f.worker.run_once().await?, "the job is not due yet");

    // Second attempt, the last: the job ends failed.
    sql_query("UPDATE jobs SET run_after = now()")
        .execute(&mut owner)
        .await?;
    assert!(f.worker.run_once().await?);
    assert_eq!(f.text("SELECT status AS v FROM jobs").await?, "failed");
    assert_eq!(f.text("SELECT attempts::text AS v FROM jobs").await?, "2");
    assert!(
        !f.worker.run_once().await?,
        "a failed job is not claimed again"
    );
    f.db.drop().await?;
    Ok(())
}
