//! Services against a real Postgres, as the application role (task T3.2,
//! REQ-SVC-001 to 004): storage, tags and filters, the unique name per project,
//! the ETag check, and tenant isolation by row-level security.

mod common;

use std::{
    collections::BTreeMap,
    time::{Duration, UNIX_EPOCH},
};

use diesel::sql_query;
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository, SortField},
    services::{
        ServiceChange, ServiceError, ServicePatch, ServiceQuery, ServiceRecord, ServiceRepository,
    },
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{TenantId, TenantName, VersionRule};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgServiceRepository, PgTenantRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    services: PgServiceRepository,
    acme: TenantId,
    globex: TenantId,
    shop: String,
    billing: String,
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
    let projects = PgProjectRepository::new(pool.clone());
    let mut made = Vec::new();
    for name in ["shop", "billing"] {
        let created = projects
            .create(
                &acme,
                ProjectRecord {
                    name: name.to_owned(),
                    description: None,
                    labels: vec![],
                    stages: vec!["dev".to_owned()],
                    actor: actor(),
                    at: UNIX_EPOCH + Duration::from_micros(1_800_000_000_000_000),
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
        made.push(created.project.id);
    }
    let billing = made.pop().ok_or("no project")?;
    let shop = made.pop().ok_or("no project")?;
    Ok(Fixture {
        db,
        services: PgServiceRepository::new(pool),
        acme,
        globex,
        shop,
        billing,
    })
}

fn record(project: &str, name: &str, tags: &[(&str, &str)]) -> ServiceRecord {
    ServiceRecord {
        project_id: project.to_owned(),
        name: name.to_owned(),
        description: Some("A service".to_owned()),
        purl: Some(format!("pkg:generic/acme/{name}")),
        tags: tags
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        version_rule: None,
        actor: actor(),
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_000_123_456),
    }
}

fn query() -> ServiceQuery {
    ServiceQuery {
        q: None,
        name: None,
        tags: vec![],
        sort: SortField::Name,
        descending: false,
        limit: 50,
        after: None,
    }
}

async fn found(f: &Fixture, q: &ServiceQuery) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let items = f
        .services
        .list(&f.acme, &f.shop, q)
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok(items.into_iter().map(|s| s.name).collect())
}

#[tokio::test]
async fn a_service_is_stored_and_read_back() -> TestResult {
    let f = fixture().await?;
    let made = f
        .services
        .create(&f.acme, record(&f.shop, "orders", &[("team", "checkout")]))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let read = f
        .services
        .get(&f.acme, &made.id)
        .await
        .map_err(|e| format!("{e:?}"))?
        .ok_or("missing")?;
    assert_eq!(read, made);
    assert_eq!(read.project_id, f.shop);
    assert_eq!(read.purl.as_deref(), Some("pkg:generic/acme/orders"));
    assert_eq!(
        read.tags,
        BTreeMap::from([("team".to_owned(), "checkout".to_owned())])
    );
    assert_eq!(read.created_by, actor());
    assert_eq!(read.updated_at, None);
    Ok(())
}

#[tokio::test]
async fn a_name_is_unique_per_project_and_archived_services_keep_it() -> TestResult {
    let f = fixture().await?;
    let made = f
        .services
        .create(&f.acme, record(&f.shop, "orders", &[]))
        .await;
    let made = made.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        f.services
            .create(&f.acme, record(&f.shop, "orders", &[]))
            .await
            .err(),
        Some(ServiceError::Conflict)
    );
    assert!(
        f.services
            .create(&f.acme, record(&f.billing, "orders", &[]))
            .await
            .is_ok()
    );
    let archive = ServiceChange {
        patch: ServicePatch {
            archived: Some(true),
            ..ServicePatch::default()
        },
        version_rule: None,
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_001_000_000),
    };
    f.services
        .update(&f.acme, &made.id, &made.etag(), archive)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        f.services
            .create(&f.acme, record(&f.shop, "orders", &[]))
            .await
            .err(),
        Some(ServiceError::Conflict)
    );
    assert!(found(&f, &query()).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn services_are_found_by_name_and_tags() -> TestResult {
    let f = fixture().await?;
    for (name, team) in [
        ("orders", "checkout"),
        ("order-history", "data"),
        ("cart", "checkout"),
    ] {
        f.services
            .create(
                &f.acme,
                record(&f.shop, name, &[("team", team), ("tier", "1")]),
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    let with = |f: fn(&mut ServiceQuery)| {
        let mut q = query();
        f(&mut q);
        q
    };
    assert_eq!(
        found(&f, &with(|q| q.q = Some("ORDER".into()))).await?,
        ["order-history", "orders"]
    );
    assert_eq!(
        found(&f, &with(|q| q.q = Some("%".into()))).await?,
        Vec::<String>::new()
    );
    assert_eq!(
        found(&f, &with(|q| q.name = Some("cart".into()))).await?,
        ["cart"]
    );
    assert_eq!(
        found(&f, &with(|q| q.tags = vec!["team:checkout".into()])).await?,
        ["cart", "orders"]
    );
    assert_eq!(
        found(&f, &with(|q| q.tags = vec!["team".into()]))
            .await?
            .len(),
        3
    );
    assert_eq!(
        found(&f, &with(|q| q.tags = vec!["missing".into()]))
            .await?
            .len(),
        0
    );
    assert_eq!(
        found(
            &f,
            &with(|q| q.tags = vec!["team:checkout".into(), "tier:1".into()])
        )
        .await?,
        ["cart", "orders"]
    );
    assert!(
        found(
            &f,
            &with(|q| q.tags = vec!["team:data".into(), "team:checkout".into()])
        )
        .await?
        .is_empty()
    );
    // a tag value that merely contains the wanted one does not match
    assert!(
        found(&f, &with(|q| q.tags = vec!["team:check".into()]))
            .await?
            .is_empty()
    );
    Ok(())
}

#[tokio::test]
async fn a_list_pages_by_a_cursor_in_both_directions() -> TestResult {
    let f = fixture().await?;
    for name in ["a", "b", "c"] {
        f.services
            .create(&f.acme, record(&f.shop, name, &[]))
            .await
            .map_err(|e| format!("{e:?}"))?;
    }
    let mut q = query();
    q.limit = 2;
    assert_eq!(found(&f, &q).await?, ["a", "b", "c"]);
    let page = f
        .services
        .list(&f.acme, &f.shop, &q)
        .await
        .map_err(|e| format!("{e:?}"))?;
    q.after = Some((page[1].name.clone(), page[1].id.clone()));
    assert_eq!(found(&f, &q).await?, ["c"]);
    q.descending = true;
    q.after = Some(("c".to_owned(), page[2].id.clone()));
    assert_eq!(found(&f, &q).await?, ["b", "a"]);
    Ok(())
}

#[tokio::test]
async fn an_update_needs_the_current_etag_and_moves_it() -> TestResult {
    let f = fixture().await?;
    let made = f
        .services
        .create(&f.acme, record(&f.shop, "orders", &[("a", "1")]))
        .await;
    let made = made.map_err(|e| format!("{e:?}"))?;
    let change = |at: u64, tags: &[(&str, &str)]| ServiceChange {
        patch: ServicePatch {
            tags: Some(
                tags.iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            ),
            ..ServicePatch::default()
        },
        version_rule: None,
        at: UNIX_EPOCH + Duration::from_micros(at),
    };
    assert_eq!(
        f.services
            .update(
                &f.acme,
                &made.id,
                "\"1\"",
                change(1_800_000_002_000_000, &[])
            )
            .await
            .err(),
        Some(ServiceError::PreconditionFailed)
    );
    let updated = f
        .services
        .update(
            &f.acme,
            &made.id,
            &made.etag(),
            change(1_800_000_002_000_000, &[("b", "2")]),
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        updated.tags,
        BTreeMap::from([("b".to_owned(), "2".to_owned())])
    );
    assert_ne!(updated.etag(), made.etag());
    assert_eq!(updated.purl, made.purl);
    assert_eq!(
        f.services
            .update(
                &f.acme,
                &made.id,
                &made.etag(),
                change(1_800_000_003_000_000, &[])
            )
            .await
            .err(),
        Some(ServiceError::PreconditionFailed)
    );
    assert_eq!(
        f.services
            .update(
                &f.acme,
                "00000000-0000-4000-8000-0000000000ff",
                &made.etag(),
                change(1, &[])
            )
            .await
            .err(),
        Some(ServiceError::NotFound)
    );
    Ok(())
}

#[tokio::test]
async fn another_tenant_sees_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    let made = f
        .services
        .create(&f.acme, record(&f.shop, "orders", &[]))
        .await;
    let made = made.map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        f.services
            .get(&f.globex, &made.id)
            .await
            .map_err(|e| format!("{e:?}"))?,
        None
    );
    assert_eq!(
        f.services.list(&f.globex, &f.shop, &query()).await.err(),
        Some(ServiceError::NotFound)
    );
    assert_eq!(
        f.services
            .create(&f.globex, record(&f.shop, "x", &[]))
            .await
            .err(),
        Some(ServiceError::NotFound)
    );
    let change = ServiceChange {
        patch: ServicePatch {
            archived: Some(true),
            ..ServicePatch::default()
        },
        version_rule: None,
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_009_000_000),
    };
    assert_eq!(
        f.services
            .update(&f.globex, &made.id, &made.etag(), change)
            .await
            .err(),
        Some(ServiceError::NotFound)
    );
    assert_eq!(found(&f, &query()).await?, ["orders"]);
    Ok(())
}

/// The database is the last line of defence: bad tags and a versioned purl are
/// refused even when the application is bypassed.
#[tokio::test]
async fn the_database_refuses_bad_tags_and_a_versioned_purl() -> TestResult {
    let f = fixture().await?;
    let mut owner = f.db.owner().await?;
    let long = "v".repeat(257);
    let many = (0..51)
        .map(|i| format!("\"k{i}\":\"\""))
        .collect::<Vec<_>>()
        .join(",");
    for (tags, purl) in [
        ("{\"Team\":\"x\"}".to_owned(), "null".to_owned()),
        (format!("{{\"k\":\"{long}\"}}"), "null".to_owned()),
        (format!("{{{many}}}"), "null".to_owned()),
        ("{\"k\":1}".to_owned(), "null".to_owned()),
        ("[]".to_owned(), "null".to_owned()),
        ("{}".to_owned(), "'pkg:generic/a/b@1'".to_owned()),
    ] {
        let insert = format!(
            "INSERT INTO services (tenant_id, project_id, name, tags, purl, created_by_kind, created_by_id, created_by_name) \
             SELECT tenant_id, id, 'x', '{tags}'::jsonb, {purl}, 'user', 'u', 'n' FROM projects LIMIT 1"
        );
        assert!(
            sql_query(insert).execute(&mut owner).await.is_err(),
            "{tags} {purl}"
        );
    }
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn a_version_rule_is_stored_replaced_and_removed() -> TestResult {
    let f = fixture().await?;
    let mut with_rule = record(&f.shop, "orders", &[]);
    with_rule.version_rule = Some(VersionRule::SemVer);
    let mut current = f
        .services
        .create(&f.acme, with_rule)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(current.version_rule, Some(VersionRule::SemVer));

    let pattern = VersionRule::pattern("v[0-9]+").map_err(|e| e.to_string())?;
    // Set a pattern, leave it alone, then remove it.
    for (step, (change, expected)) in [
        (Some(Some(pattern.clone())), Some(pattern.clone())),
        (None, Some(pattern)),
        (Some(None), None),
    ]
    .into_iter()
    .enumerate()
    {
        let change = ServiceChange {
            patch: ServicePatch::default(),
            version_rule: change,
            at: current.created_at + Duration::from_secs(step as u64 + 1),
        };
        current = f
            .services
            .update(&f.acme, &current.id, &current.etag(), change)
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert_eq!(current.version_rule, expected, "step {step}");
    }
    // The change history shows the rule being set and removed (ADR 0023).
    #[derive(diesel::QueryableByName)]
    struct Line {
        #[diesel(sql_type = diesel::sql_types::BigInt)]
        rows: i64,
    }
    let mut owner = f.db.owner().await?;
    let history: Line = sql_query(
        "SELECT count(*) AS rows FROM change_log WHERE entity = 'service' \
         AND operation = 'update' AND changes ? 'version_pattern'",
    )
    .get_result(&mut owner)
    .await?;
    assert_eq!(history.rows, 2);
    Ok(())
}
