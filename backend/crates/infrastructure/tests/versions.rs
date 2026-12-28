//! Service versions against a real Postgres, as the application role (task
//! T4.1, REQ-VER-001, 002, 004): storage, the unique version per service,
//! the documented order with cursor paging in both directions, the ETag check,
//! the archive audit, and tenant isolation by row-level security.

mod common;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    services::{ServiceRecord, ServiceRepository},
    tenants::{NewTenant, TenantRepository},
    versions::{
        Lookup, VersionChange, VersionError, VersionPatch, VersionPut, VersionQuery, VersionRecord,
        VersionRepository, VersionSort, Versions,
    },
};
use tracersaurus_domain::{Role, TenantId, TenantName, sort_key};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgServiceRepository, PgTenantRepository, PgVersionRepository,
    TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    versions: PgVersionRepository,
    services: PgServiceRepository,
    acme: TenantId,
    globex: TenantId,
    service: String,
}

fn actor() -> Actor {
    Actor {
        kind: ActorKind::User,
        id: "u-1".to_owned(),
        display_name: "Release Manager".to_owned(),
    }
}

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
    let at = UNIX_EPOCH + Duration::from_micros(1_800_000_000_000_000);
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
    let services = PgServiceRepository::new(pool.clone());
    let service = services
        .create(
            &acme,
            ServiceRecord {
                project_id: project,
                name: "orders".to_owned(),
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
    Ok(Fixture {
        db,
        versions: PgVersionRepository::new(pool),
        services,
        acme,
        globex,
        service,
    })
}

fn record(service: &str, version: &str, tags: &[(&str, &str)]) -> VersionRecord {
    VersionRecord {
        service_id: service.to_owned(),
        version: version.to_owned(),
        sort: sort_key(version),
        release_notes: Some(format!("Notes of {version}")),
        tags: tags
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        actor: actor(),
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_000_123_456),
    }
}

fn query(sort: VersionSort, descending: bool) -> VersionQuery {
    VersionQuery {
        include_archived: false,
        tags: vec![],
        sort,
        descending,
        limit: 50,
        after: None,
    }
}

async fn found(f: &Fixture, q: &VersionQuery) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let items = f
        .versions
        .list(&f.acme, &f.service, q)
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok(items.into_iter().map(|v| v.version).collect())
}

#[tokio::test]
async fn a_version_is_stored_and_read_back() -> TestResult {
    let f = fixture().await?;
    let made = f
        .versions
        .create(
            &f.acme,
            record(&f.service, "3.4.0", &[("commit", "abc123")]),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(made.version, "3.4.0");
    assert_eq!(made.release_notes.as_deref(), Some("Notes of 3.4.0"));
    assert_eq!(made.tags.get("commit").map(String::as_str), Some("abc123"));
    assert_eq!(
        made.created_at,
        UNIX_EPOCH + Duration::from_micros(1_800_000_000_123_456)
    );
    assert!(made.updated_at.is_none() && !made.archived);
    let read = f
        .versions
        .get(&f.acme, &made.id)
        .await
        .map_err(|e| format!("{e:?}"))?
        .ok_or("missing")?;
    assert_eq!(read, made);
    let looked_up = f
        .versions
        .find(&f.acme, &f.service, "3.4.0")
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(looked_up, Lookup::Found(Box::new(made)));
    assert_eq!(
        f.versions.find(&f.acme, &f.service, "9.9.9").await.ok(),
        Some(Lookup::Missing)
    );
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn a_version_string_is_unique_per_service_and_case_sensitive() -> TestResult {
    let f = fixture().await?;
    for v in ["1.2", "1.2.0", "v1.2.0", "V1.2.0"] {
        f.versions
            .create(&f.acme, record(&f.service, v, &[]))
            .await
            .map_err(|e| format!("{v}: {e:?}"))?;
    }
    let again = f
        .versions
        .create(&f.acme, record(&f.service, "1.2", &[]))
        .await;
    assert_eq!(again.err(), Some(VersionError::Conflict));
    assert_eq!(
        found(&f, &query(VersionSort::Version, false)).await?.len(),
        4
    );
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn creating_the_same_version_at_once_lets_exactly_one_win() -> TestResult {
    let f = Arc::new(fixture().await?);
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let f = f.clone();
        tasks.push(tokio::spawn(async move {
            f.versions
                .create(&f.acme, record(&f.service, "7.0.0", &[]))
                .await
        }));
    }
    let mut wins = 0;
    for task in tasks {
        match task.await? {
            Ok(_) => wins += 1,
            Err(e) => assert_eq!(e, VersionError::Conflict),
        }
    }
    assert_eq!(wins, 1);
    assert_eq!(
        found(&f, &query(VersionSort::Version, false)).await?,
        ["7.0.0"]
    );
    Ok(())
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

/// #261: pipeline jobs that write one version at the same time, without
/// `If-Match`, all succeed; with it, exactly one does.
#[tokio::test]
async fn parallel_puts_of_one_version_all_succeed_without_if_match() -> TestResult {
    let f = Arc::new(fixture().await?);
    let versions = Arc::new(Versions::new(
        Arc::new(f.versions.clone()),
        Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000))),
        Arc::new(TracingAuditLog),
    ));
    let context = AuthContext {
        method: AuthMethod::Dev,
        tenant_id: f.acme.clone(),
        tenant: TenantName::new("acme")?,
        user_id: "u".to_owned(),
        subject: "s".to_owned(),
        display_name: "U".to_owned(),
        role: Role::User,
        api_key_id: None,
    };
    let put = |job: usize, if_match: Option<String>| {
        let (versions, context, service) = (versions.clone(), context.clone(), f.service.clone());
        tokio::spawn(async move {
            let input = VersionPut {
                release_notes: None,
                tags: Some(BTreeMap::from([("job".to_owned(), job.to_string())])),
            };
            versions
                .put(&context, &service, "r0", if_match.as_deref(), input)
                .await
        })
    };

    let jobs: Vec<_> = (0..20).map(|job| put(job, None)).collect();
    let mut created = 0;
    for job in jobs {
        let (_, made) = job.await?.map_err(|e| format!("{e:?}"))?;
        created += usize::from(made);
    }
    assert_eq!(created, 1);
    let mut owner = f.db.owner().await?;
    let written: Count =
        sql_query("SELECT count(*) AS n FROM change_log WHERE entity = 'serviceVersion'")
            .get_result(&mut owner)
            .await?;
    assert_eq!(written.n, 20, "every write is in the history");

    let (current, _) = put(100, None).await?.map_err(|e| format!("{e:?}"))?;
    let jobs: Vec<_> = (0..8).map(|job| put(job, Some(current.etag()))).collect();
    let mut won = 0;
    for job in jobs {
        match job.await? {
            Ok(_) => won += 1,
            Err(error) => assert_eq!(error, VersionError::PreconditionFailed),
        }
    }
    assert_eq!(won, 1);
    Ok(())
}

#[tokio::test]
async fn versions_sort_by_the_documented_order_and_page_in_both_directions() -> TestResult {
    let f = fixture().await?;
    for v in [
        "1.10.0",
        "1.9.0",
        "main",
        "nightly",
        "1.10.0-rc.1",
        "v1.10.0",
        "1.2",
        "1.2.0",
    ] {
        f.versions
            .create(&f.acme, record(&f.service, v, &[]))
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    assert_eq!(
        found(&f, &query(VersionSort::Version, false)).await?,
        [
            "1.2",
            "1.2.0",
            "1.9.0",
            "1.10.0-rc.1",
            "1.10.0",
            "v1.10.0",
            "main",
            "nightly"
        ]
    );
    assert_eq!(
        found(&f, &query(VersionSort::Version, true)).await?,
        [
            "v1.10.0",
            "1.10.0",
            "1.10.0-rc.1",
            "1.9.0",
            "1.2.0",
            "1.2",
            "nightly",
            "main"
        ]
    );
    for sort in [VersionSort::Version, VersionSort::CreatedAt] {
        for descending in [false, true] {
            let all = found(&f, &query(sort, descending)).await?;
            let mut seen = Vec::new();
            let mut after = None;
            loop {
                let q = VersionQuery {
                    limit: 3,
                    after: after.clone(),
                    ..query(sort, descending)
                };
                let rows = f
                    .versions
                    .list(&f.acme, &f.service, &q)
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                seen.extend(rows.iter().take(3).map(|v| v.version.clone()));
                if rows.len() <= 3 {
                    break;
                }
                let last = &rows[2];
                after = Some((last.sort_key(sort), last.id.clone()));
            }
            assert_eq!(seen, all, "{sort:?} descending={descending}");
        }
    }
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn tags_and_archived_filters_apply() -> TestResult {
    let f = fixture().await?;
    let a = f
        .versions
        .create(&f.acme, record(&f.service, "1.0.0", &[("env", "ci")]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.versions
        .create(&f.acme, record(&f.service, "2.0.0", &[]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let with_tag = VersionQuery {
        tags: vec!["env:ci".to_owned()],
        ..query(VersionSort::Version, false)
    };
    assert_eq!(found(&f, &with_tag).await?, ["1.0.0"]);
    let key_only = VersionQuery {
        tags: vec!["env".to_owned()],
        ..query(VersionSort::Version, false)
    };
    assert_eq!(found(&f, &key_only).await?, ["1.0.0"]);
    let change = VersionChange {
        patch: VersionPatch {
            archived: Some(true),
            ..VersionPatch::default()
        },
        actor: actor(),
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_001_000_000),
    };
    f.versions
        .update(&f.acme, &a.id, &a.etag(), change)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        found(&f, &query(VersionSort::Version, false)).await?,
        ["2.0.0"]
    );
    let all = VersionQuery {
        include_archived: true,
        ..query(VersionSort::Version, false)
    };
    assert_eq!(found(&f, &all).await?, ["1.0.0", "2.0.0"]);
    f.db.drop().await?;
    Ok(())
}

#[derive(QueryableByName)]
struct Audit {
    #[diesel(sql_type = Text)]
    who: String,
}

#[tokio::test]
async fn update_checks_the_etag_and_records_who_archived() -> TestResult {
    let f = fixture().await?;
    let made = f
        .versions
        .create(&f.acme, record(&f.service, "1.0.0", &[]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let at = UNIX_EPOCH + Duration::from_micros(1_800_000_005_000_001);
    let notes = |text: &str| VersionChange {
        patch: VersionPatch {
            release_notes: Some(text.to_owned()),
            tags: Some(BTreeMap::from([("k".to_owned(), "v".to_owned())])),
            archived: None,
        },
        actor: actor(),
        at,
    };
    let updated = f
        .versions
        .update(&f.acme, &made.id, &made.etag(), notes("New"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(updated.release_notes.as_deref(), Some("New"));
    assert_eq!(updated.updated_at, Some(at));
    assert_ne!(updated.etag(), made.etag());
    // The old ETag is stale now.
    assert_eq!(
        f.versions
            .update(&f.acme, &made.id, &made.etag(), notes("Again"))
            .await
            .err(),
        Some(VersionError::PreconditionFailed)
    );
    let archive = VersionChange {
        patch: VersionPatch {
            archived: Some(true),
            ..VersionPatch::default()
        },
        actor: Actor {
            kind: ActorKind::User,
            id: "u-9".to_owned(),
            display_name: "Archivist".to_owned(),
        },
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_006_000_000),
    };
    let archived = f
        .versions
        .update(&f.acme, &made.id, &updated.etag(), archive)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(archived.archived);
    let mut owner = f.db.owner().await?;
    let rows: Vec<Audit> = sql_query("SELECT archive_changed_by_id AS who FROM service_versions")
        .load(&mut owner)
        .await?;
    assert_eq!(rows.first().map(|r| r.who.as_str()), Some("u-9"));
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn another_tenant_sees_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    let made = f
        .versions
        .create(&f.acme, record(&f.service, "1.0.0", &[]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(f.versions.get(&f.globex, &made.id).await.ok(), Some(None));
    assert_eq!(
        f.versions.find(&f.globex, &f.service, "1.0.0").await.ok(),
        Some(Lookup::NoService)
    );
    assert_eq!(
        f.versions
            .list(&f.globex, &f.service, &query(VersionSort::Version, false))
            .await
            .err(),
        Some(VersionError::NotFound)
    );
    assert_eq!(
        f.versions
            .create(&f.globex, record(&f.service, "2.0.0", &[]))
            .await
            .err(),
        Some(VersionError::NotFound)
    );
    let change = VersionChange {
        patch: VersionPatch {
            archived: Some(true),
            ..VersionPatch::default()
        },
        actor: actor(),
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_009_000_000),
    };
    assert_eq!(
        f.versions
            .update(&f.globex, &made.id, &made.etag(), change)
            .await
            .err(),
        Some(VersionError::NotFound)
    );
    assert_eq!(
        found(&f, &query(VersionSort::Version, false)).await?,
        ["1.0.0"]
    );
    f.db.drop().await?;
    Ok(())
}

/// The database is the last line of defence: a bad version string, bad tags and
/// a service of another project are refused even when the application is bypassed.
#[tokio::test]
async fn the_database_refuses_bad_rows() -> TestResult {
    let f = fixture().await?;
    let mut owner = f.db.owner().await?;
    let long = "9".repeat(129);
    for (version, tags) in [
        ("-1.0".to_owned(), "{}".to_owned()),
        ("1.0 beta".to_owned(), "{}".to_owned()),
        (long, "{}".to_owned()),
        ("1.0.0".to_owned(), "{\"Bad\":\"x\"}".to_owned()),
    ] {
        let insert = format!(
            "INSERT INTO service_versions (tenant_id, project_id, service_id, version, sort_parseable, sort_key, tags, created_by_kind, created_by_id, created_by_name) \
             SELECT tenant_id, project_id, id, '{version}', true, 'A', '{tags}'::jsonb, 'user', 'u', 'n' FROM services LIMIT 1"
        );
        assert!(
            sql_query(insert).execute(&mut owner).await.is_err(),
            "{version} {tags}"
        );
    }
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn the_service_reports_its_newest_version_that_is_not_archived() -> TestResult {
    let f = fixture().await?;
    let read = |f: &Fixture| {
        let (services, acme, service) = (f.services.clone(), f.acme.clone(), f.service.clone());
        async move {
            Ok::<_, Box<dyn std::error::Error>>(
                services
                    .get(&acme, &service)
                    .await
                    .map_err(|e| format!("{e:?}"))?
                    .ok_or("missing")?
                    .latest_version,
            )
        }
    };
    assert_eq!(read(&f).await?, None);
    for v in ["1.9.0", "1.10.0", "main"] {
        f.versions
            .create(&f.acme, record(&f.service, v, &[]))
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    assert_eq!(read(&f).await?.as_deref(), Some("1.10.0"));
    let top = f
        .versions
        .find(&f.acme, &f.service, "1.10.0")
        .await
        .map_err(|e| format!("{e:?}"))?;
    let Lookup::Found(top) = top else {
        return Err("missing".into());
    };
    let archive = VersionChange {
        patch: VersionPatch {
            archived: Some(true),
            ..VersionPatch::default()
        },
        actor: actor(),
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_001_000_000),
    };
    f.versions
        .update(&f.acme, &top.id, &top.etag(), archive)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(read(&f).await?.as_deref(), Some("1.9.0"));
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn a_new_version_must_follow_the_rule_of_the_service() -> TestResult {
    let f = fixture().await?;
    f.versions
        .create(&f.acme, record(&f.service, "old-1", &[]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let mut conn = f.db.owner().await?;
    sql_query("UPDATE services SET version_format = 'semver'")
        .execute(&mut conn)
        .await?;
    let refused = f
        .versions
        .create(&f.acme, record(&f.service, "v2", &[]))
        .await;
    assert!(
        matches!(&refused, Err(VersionError::Invalid(p)) if p[0].pointer == "#/path/version"),
        "{refused:?}"
    );
    assert!(
        f.versions
            .create(&f.acme, record(&f.service, "2.0.0", &[]))
            .await
            .is_ok()
    );
    assert_eq!(
        found(&f, &query(VersionSort::Version, false)).await?.len(),
        2
    );
    Ok(())
}
