//! Projects and stages against a real Postgres, as the application role
//! (task T2.1, REQ-PROJ-001 to 005): storage, the unique name, the ETag check,
//! and tenant isolation by row-level security.

mod common;

use std::time::{Duration, UNIX_EPOCH};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    projects::{
        Actor, ActorKind, ProjectChange, ProjectError, ProjectPatch, ProjectRecord,
        ProjectRepository,
    },
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgTenantRepository,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    projects: PgProjectRepository,
    acme: TenantId,
    globex: TenantId,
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
    Ok(Fixture {
        db,
        projects: PgProjectRepository::new(pool),
        acme,
        globex,
    })
}

fn record(name: &str) -> ProjectRecord {
    ProjectRecord {
        name: name.to_owned(),
        description: Some("A project".to_owned()),
        labels: vec!["payments".to_owned(), "web".to_owned()],
        stages: vec!["dev".to_owned(), "qa".to_owned(), "prod".to_owned()],
        actor: Actor {
            kind: ActorKind::User,
            id: "u-1".to_owned(),
            display_name: "Release Manager".to_owned(),
        },
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_000_123_456),
    }
}

fn rename(name: &str, micros: u64) -> ProjectChange {
    ProjectChange {
        patch: ProjectPatch {
            name: Some(name.to_owned()),
            ..ProjectPatch::default()
        },
        at: UNIX_EPOCH + Duration::from_micros(micros),
    }
}

#[derive(QueryableByName)]
struct Name {
    #[diesel(sql_type = Text)]
    name: String,
}

#[tokio::test]
async fn a_project_is_stored_with_its_stages_and_read_back() -> TestResult {
    let f = fixture().await?;
    let created = f
        .projects
        .create(&f.acme, record("shop"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let p = &created.project;
    assert_eq!(
        (p.name.as_str(), p.description.as_deref()),
        ("shop", Some("A project"))
    );
    assert_eq!(p.labels, ["payments", "web"]);
    assert!(!p.archived);
    assert_eq!(
        p.created_at,
        UNIX_EPOCH + Duration::from_micros(1_800_000_000_123_456)
    );
    assert_eq!(p.created_by.id, "u-1");
    assert_eq!(p.created_by.kind, ActorKind::User);
    assert_eq!(p.updated_at, None);
    let stages: Vec<_> = created
        .stages
        .iter()
        .map(|s| (s.name.as_str(), s.position, s.release_of_record))
        .collect();
    assert_eq!(
        stages,
        [("dev", 0, false), ("qa", 1, false), ("prod", 2, true)]
    );

    let read = f
        .projects
        .get(&f.acme, &p.id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(read.as_ref(), Some(p));
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn names_are_unique_per_tenant_and_case_sensitive() -> TestResult {
    let f = fixture().await?;
    f.projects
        .create(&f.acme, record("shop"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        f.projects
            .create(&f.acme, record("shop"))
            .await
            .unwrap_err(),
        ProjectError::Conflict
    );
    assert!(f.projects.create(&f.acme, record("Shop")).await.is_ok());
    assert!(f.projects.create(&f.globex, record("shop")).await.is_ok());
    // A failed create leaves nothing behind: no half-made project, no stages.
    let mut owner = f.db.owner().await?;
    let count: Vec<Name> = sql_query("SELECT count(*)::text AS name FROM stages")
        .load(&mut owner)
        .await?;
    assert_eq!(count[0].name, "9"); // three projects, three stages each
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn another_tenant_sees_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    let created = f
        .projects
        .create(&f.acme, record("shop"))
        .await
        .map_err(|e| format!("{e:?}"))?
        .project;
    assert_eq!(f.projects.get(&f.globex, &created.id).await, Ok(None));
    let stolen = f
        .projects
        .update(
            &f.globex,
            &created.id,
            &created.etag(),
            rename("mine", 1_800_000_001_000_000),
        )
        .await;
    assert_eq!(stolen.unwrap_err(), ProjectError::NotFound);
    let still = f
        .projects
        .get(&f.acme, &created.id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(still.map(|p| p.name), Some("shop".to_owned()));
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn an_update_checks_the_etag_atomically() -> TestResult {
    let f = fixture().await?;
    let created = f
        .projects
        .create(&f.acme, record("shop"))
        .await
        .map_err(|e| format!("{e:?}"))?
        .project;
    let stale = f
        .projects
        .update(
            &f.acme,
            &created.id,
            "\"1\"",
            rename("x", 1_800_000_001_000_000),
        )
        .await;
    assert_eq!(stale.unwrap_err(), ProjectError::PreconditionFailed);

    let change = ProjectChange {
        patch: ProjectPatch {
            name: Some("store".to_owned()),
            description: Some("Web shop".to_owned()),
            labels: Some(vec!["web".to_owned()]),
            archived: Some(true),
        },
        at: UNIX_EPOCH + Duration::from_micros(1_800_000_001_000_000),
    };
    let updated = f
        .projects
        .update(&f.acme, &created.id, &created.etag(), change)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!((updated.name.as_str(), updated.archived), ("store", true));
    assert_eq!(updated.labels, ["web"]);
    assert_eq!(updated.description.as_deref(), Some("Web shop"));
    assert_eq!(
        updated.updated_at,
        Some(UNIX_EPOCH + Duration::from_micros(1_800_000_001_000_000))
    );
    assert_ne!(updated.etag(), created.etag());

    // The old ETag is stale now; the new one is current.
    let again = f
        .projects
        .update(
            &f.acme,
            &created.id,
            &created.etag(),
            rename("y", 1_800_000_002_000_000),
        )
        .await;
    assert_eq!(again.unwrap_err(), ProjectError::PreconditionFailed);
    assert!(
        f.projects
            .update(
                &f.acme,
                &created.id,
                &updated.etag(),
                rename("y", 1_800_000_002_000_000)
            )
            .await
            .is_ok()
    );
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn renaming_to_a_taken_name_conflicts_and_changes_nothing() -> TestResult {
    let f = fixture().await?;
    f.projects
        .create(&f.acme, record("shop"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let cart = f
        .projects
        .create(&f.acme, record("cart"))
        .await
        .map_err(|e| format!("{e:?}"))?
        .project;
    let result = f
        .projects
        .update(
            &f.acme,
            &cart.id,
            &cart.etag(),
            rename("shop", 1_800_000_001_000_000),
        )
        .await;
    assert_eq!(result.unwrap_err(), ProjectError::Conflict);
    let read = f
        .projects
        .get(&f.acme, &cart.id)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(read, Some(cart));
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn the_database_refuses_what_the_rules_forbid() -> TestResult {
    // The last line of defence: even a bug in the application cannot store these.
    let f = fixture().await?;
    let mut owner = f.db.owner().await?;
    let tenant = f.acme.as_str();
    let actor = "'user', 'u', 'U'";
    let base = |name: &str, labels: &str| {
        format!(
            "INSERT INTO projects (tenant_id, name, labels, created_by_kind, created_by_id, created_by_name) \
             VALUES ('{tenant}', '{name}', {labels}, {actor})"
        )
    };
    for bad in [
        base(" lead", "'{}'"),
        base("", "'{}'"),
        base("ok", "'{Upper}'"),
        base("ok", "'{a,a}'"),
        base(
            "ok",
            &format!(
                "'{{{}}}'",
                (0..21)
                    .map(|i| format!("l{i}"))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        ),
    ] {
        assert!(sql_query(&bad).execute(&mut owner).await.is_err(), "{bad}");
    }
    assert!(
        sql_query(base("fine", "'{a,b}'"))
            .execute(&mut owner)
            .await
            .is_ok()
    );
    // A stage of a project of another tenant is refused by the foreign key.
    let project: Vec<Name> = sql_query("SELECT id::text AS name FROM projects LIMIT 1")
        .load(&mut owner)
        .await?;
    let cross = format!(
        "INSERT INTO stages (tenant_id, project_id, name, position, created_by_kind, created_by_id, created_by_name) \
         VALUES ('{}', '{}', 'dev', 0, {actor})",
        f.globex, project[0].name
    );
    assert!(sql_query(cross).execute(&mut owner).await.is_err());
    f.db.drop().await?;
    Ok(())
}

// ---- search (T2.2, REQ-PROJ-006) ----

use tracersaurus_application::projects::{ProjectQuery, SortField};

fn query() -> ProjectQuery {
    ProjectQuery {
        q: None,
        name: None,
        labels: vec![],
        archived: false,
        sort: SortField::Name,
        descending: false,
        limit: 50,
        after: None,
    }
}

async fn seed(
    f: &Fixture,
    tenant: &TenantId,
    name: &str,
    labels: &[&str],
) -> Result<(), Box<dyn std::error::Error>> {
    let mut r = record(name);
    r.labels = labels.iter().map(|l| (*l).to_owned()).collect();
    f.projects
        .create(tenant, r)
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok(())
}

async fn found(f: &Fixture, q: ProjectQuery) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let rows = f
        .projects
        .list(&f.acme, &q)
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok(rows.into_iter().map(|p| p.name).collect())
}

#[tokio::test]
async fn projects_are_found_by_name_substring_exact_name_and_labels() -> TestResult {
    let f = fixture().await?;
    seed(&f, &f.acme, "shop", &["web"]).await?;
    seed(&f, &f.acme, "shop-admin", &["web", "internal"]).await?;
    seed(&f, &f.acme, "billing", &["payments"]).await?;
    seed(&f, &f.globex, "shop-secret", &["web"]).await?;
    let q = |q: Option<&str>, name: Option<&str>, labels: &[&str]| ProjectQuery {
        q: q.map(str::to_owned),
        name: name.map(str::to_owned),
        labels: labels.iter().map(|l| (*l).to_owned()).collect(),
        archived: false,
        ..query()
    };
    assert_eq!(
        found(&f, q(Some("SHOP"), None, &[])).await?,
        ["shop", "shop-admin"]
    );
    assert_eq!(found(&f, q(None, Some("shop"), &[])).await?, ["shop"]);
    assert_eq!(
        found(&f, q(None, None, &["web"])).await?,
        ["shop", "shop-admin"]
    );
    assert_eq!(
        found(&f, q(None, None, &["web", "internal"])).await?,
        ["shop-admin"]
    );
    assert!(found(&f, q(Some("bill"), None, &["web"])).await?.is_empty());
    // Wildcards in the input are plain characters.
    assert!(found(&f, q(Some("%"), None, &[])).await?.is_empty());
    assert!(found(&f, q(Some("sh_p"), None, &[])).await?.is_empty());
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn paging_in_both_directions_visits_each_project_once() -> TestResult {
    let f = fixture().await?;
    for name in ["d", "a", "c", "b", "e"] {
        seed(&f, &f.acme, name, &[]).await?;
    }
    for (sort, descending, expected) in [
        (SortField::Name, false, "abcde"),
        (SortField::Name, true, "edcba"),
        (SortField::CreatedAt, false, "daceb"),
    ] {
        let mut seen = String::new();
        let mut after = None;
        loop {
            let q = ProjectQuery {
                sort,
                descending,
                limit: 2,
                after: after.clone(),
                ..query()
            };
            let rows = f
                .projects
                .list(&f.acme, &q)
                .await
                .map_err(|e| format!("{e:?}"))?;
            seen.extend(rows.iter().take(2).map(|p| p.name.as_str()));
            if rows.len() <= 2 {
                break;
            }
            after = Some((rows[1].sort_key(sort), rows[1].id.clone()));
        }
        // Equal `created_at` falls back to the ID, so only the set is fixed there.
        if sort == SortField::Name {
            assert_eq!(seen, expected);
        } else {
            let mut letters: Vec<char> = seen.chars().collect();
            letters.sort_unstable();
            assert_eq!(letters.into_iter().collect::<String>(), "abcde");
        }
    }
    f.db.drop().await?;
    Ok(())
}

#[tokio::test]
async fn archived_projects_leave_the_list_and_labels_are_counted_per_tenant() -> TestResult {
    let f = fixture().await?;
    seed(
        &f,
        &f.acme,
        "a",
        &["web", "Critical".to_lowercase().as_str()],
    )
    .await?;
    seed(&f, &f.acme, "b", &["web"]).await?;
    seed(&f, &f.globex, "c", &["other"]).await?;
    let a = f
        .projects
        .list(
            &f.acme,
            &ProjectQuery {
                name: Some("a".into()),
                ..query()
            },
        )
        .await;
    let a = a.map_err(|e| format!("{e:?}"))?.remove(0);
    f.projects
        .update(
            &f.acme,
            &a.id,
            &a.etag(),
            ProjectChange {
                patch: ProjectPatch {
                    archived: Some(true),
                    ..ProjectPatch::default()
                },
                at: UNIX_EPOCH + Duration::from_micros(1_800_000_001_000_000),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(found(&f, query()).await?, ["b"]);
    let labels = f
        .projects
        .labels(&f.acme, None, 50, None)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let pairs: Vec<_> = labels.iter().map(|l| (l.label.as_str(), l.count)).collect();
    assert_eq!(pairs, [("web", 1)]);
    let web = f
        .projects
        .labels(&f.acme, Some("W"), 50, None)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(web.len(), 1);
    let none = f
        .projects
        .labels(&f.acme, None, 50, Some("web"))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(none.is_empty());
    f.db.drop().await?;
    Ok(())
}

#[derive(QueryableByName)]
struct Plan {
    #[diesel(sql_type = Text, column_name = "QUERY PLAN")]
    line: String,
}

#[tokio::test]
async fn the_name_search_uses_the_trigram_index() -> TestResult {
    let f = fixture().await?;
    let mut owner = f.db.owner().await?;
    let tenant = f.acme.as_str();
    sql_query(format!(
        "INSERT INTO projects (tenant_id, name, created_by_kind, created_by_id, created_by_name) \
         SELECT '{tenant}', 'project-' || md5(g::text), 'user', 'u', 'U' FROM generate_series(1, 5000) g"
    ))
    .execute(&mut owner)
    .await?;
    sql_query("ANALYZE projects").execute(&mut owner).await?;
    // On a few thousand rows the planner may rightly prefer a scan; this proves
    // the index can serve the predicate, which is what matters as data grows.
    sql_query("SET enable_seqscan = off")
        .execute(&mut owner)
        .await?;
    let plan: Vec<Plan> =
        sql_query("EXPLAIN SELECT id FROM projects WHERE name ILIKE '%abc123%' AND NOT archived")
            .load(&mut owner)
            .await?;
    let plan = plan
        .into_iter()
        .map(|l| l.line)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(plan.contains("projects_name_trgm"), "{plan}");
    f.db.drop().await?;
    Ok(())
}
