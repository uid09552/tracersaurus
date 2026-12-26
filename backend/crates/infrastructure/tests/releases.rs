//! Registering a release in one call against a real Postgres, as the
//! application role (REQ-VER-009 to 011): one transaction, callers at the same
//! time, and tenant isolation by row-level security.

mod common;

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::{AsyncPgConnection, RunQueryDsl};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    releases::{NewRelease, ReleaseError, Releases},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{Role, TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgReleaseRepository, PgTenantRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

struct Fixture {
    db: TestDb,
    releases: Arc<Releases>,
    acme: AuthContext,
    globex: AuthContext,
    project: String,
    /// The owner of the tables, to count rows of every tenant.
    owner: AsyncPgConnection,
}

#[derive(QueryableByName)]
struct Line {
    #[diesel(sql_type = Text)]
    line: String,
}

fn context(tenant: TenantId, name: &str) -> Result<AuthContext, Box<dyn std::error::Error>> {
    Ok(AuthContext {
        method: AuthMethod::ApiKey,
        tenant_id: tenant,
        tenant: TenantName::new(name)?,
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Pipeline".to_owned(),
        role: Role::User,
        api_key_id: None,
    })
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    let db = TestDb::create().await?;
    db::migrate(&db.url).await?;
    let pool = db::pool(&DbSettings {
        url: db.app_url().await?,
        pool_size: 8,
        connect_timeout: Duration::from_secs(5),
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
                stages: vec!["int".to_owned(), "prod".to_owned()],
                actor: Actor {
                    kind: ActorKind::User,
                    id: "u-1".to_owned(),
                    display_name: "Release Manager".to_owned(),
                },
                at: UNIX_EPOCH + Duration::from_secs(1_800_000_000),
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?
        .project
        .id;
    let owner = db.owner().await?;
    Ok(Fixture {
        db,
        owner,
        releases: Arc::new(Releases::new(
            Arc::new(PgReleaseRepository::new(pool)),
            Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(1_800_000_000))),
            Arc::new(TracingAuditLog),
        )),
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        project,
    })
}

fn release(date: Option<&str>, kind: Option<&str>) -> NewRelease {
    NewRelease {
        project: "shop".to_owned(),
        service: "orders".to_owned(),
        version: "1.0.0".to_owned(),
        stage: Some("Prod".to_owned()),
        date: date.map(str::to_owned),
        kind: kind.map(str::to_owned),
        ..NewRelease::default()
    }
}

impl Fixture {
    /// How many services, versions, events and history entries of these exist.
    async fn counts(&mut self) -> Result<String, diesel::result::Error> {
        let row: Line = sql_query(
            "SELECT (SELECT count(*) FROM services) || ' ' || (SELECT count(*) FROM service_versions) \
             || ' ' || (SELECT count(*) FROM stage_events) AS line",
        )
        .get_result(&mut self.owner)
        .await?;
        Ok(row.line)
    }
}

#[tokio::test]
async fn one_call_stores_everything_and_a_repeat_nothing() -> TestResult {
    let mut f = fixture().await?;
    let mut input = release(None, None);
    input.release_notes = Some("First".to_owned());
    input.tags = Some(BTreeMap::from([("commit".to_owned(), "abc".to_owned())]));
    let made = f
        .releases
        .register(&f.acme, input.clone())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(made.created);
    assert_eq!(made.version.service_name, "orders");
    assert_eq!(made.version.project_id, f.project);
    let again = f
        .releases
        .register(&f.acme, input)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(!again.created);
    assert_eq!(again.version, made.version);
    assert_eq!(f.counts().await?, "1 1 1");
    // The project by its ID, and new notes on the same version.
    let mut change = release(None, None);
    change.project = f.project.clone();
    change.release_notes = Some("Better".to_owned());
    let changed = f
        .releases
        .register(&f.acme, change)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(changed.version.release_notes.as_deref(), Some("Better"));
    assert_eq!(changed.version.tags["commit"], "abc");
    assert_eq!(f.counts().await?, "1 1 1");
    f.db.drop().await
}

#[tokio::test]
async fn a_refused_call_stores_nothing() -> TestResult {
    let mut f = fixture().await?;
    f.releases
        .register(&f.acme, release(None, None))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let mut wrong = release(Some("2027-01-01"), None);
    wrong.release_notes = Some("Must not be stored".to_owned());
    assert!(matches!(
        f.releases.register(&f.acme, wrong).await,
        Err(ReleaseError::AlreadyReleased(_))
    ));
    let mut unknown = release(None, None);
    unknown.service = "billing".to_owned();
    unknown.stage = Some("nope".to_owned());
    assert!(matches!(
        f.releases.register(&f.acme, unknown).await,
        Err(ReleaseError::Invalid { .. })
    ));
    assert_eq!(f.counts().await?, "1 1 1");
    let notes: Line =
        sql_query("SELECT coalesce(release_notes, 'none') AS line FROM service_versions")
            .get_result(&mut f.owner)
            .await?;
    assert_eq!(notes.line, "none");
    f.db.drop().await
}

/// REQ-VER-011: two pipelines at once store one service, one version, one event.
#[tokio::test]
async fn the_same_call_many_times_at_once_is_stored_once() -> TestResult {
    let mut f = fixture().await?;
    for (kind, date, counts) in [
        (Some("planned"), Some("2027-02-01"), "1 1 1"),
        (None, None, "1 1 2"),
    ] {
        let calls: Vec<_> = (0..8)
            .map(|_| {
                let (releases, who) = (f.releases.clone(), f.acme.clone());
                let input = release(date, kind);
                tokio::spawn(async move { releases.register(&who, input).await })
            })
            .collect();
        let mut created = 0;
        for call in calls {
            let done = call.await?.map_err(|e| format!("{e:?}"))?;
            created += usize::from(done.created);
        }
        assert_eq!(created, usize::from(kind.is_some()));
        assert_eq!(f.counts().await?, counts);
    }
    f.db.drop().await
}

#[tokio::test]
async fn another_tenant_never_reaches_the_project() -> TestResult {
    let mut f = fixture().await?;
    for project in ["shop".to_owned(), f.project.clone()] {
        let input = NewRelease {
            project,
            ..release(None, None)
        };
        assert!(matches!(
            f.releases.register(&f.globex, input).await,
            Err(ReleaseError::Invalid { .. })
        ));
    }
    assert_eq!(f.counts().await?, "0 0 0");
    f.db.drop().await
}

#[tokio::test]
async fn archived_things_are_refused() -> TestResult {
    let mut f = fixture().await?;
    f.releases
        .register(&f.acme, release(None, None))
        .await
        .map_err(|e| format!("{e:?}"))?;
    for table in ["service_versions", "services", "projects"] {
        let flag = |on: bool| format!("UPDATE {table} SET archived = {on}");
        sql_query(flag(true)).execute(&mut f.owner).await?;
        let refused = f.releases.register(&f.acme, release(None, None)).await;
        assert!(
            matches!(
                refused,
                Err(ReleaseError::VersionArchived | ReleaseError::Conflict(_))
            ),
            "{table}: {refused:?}"
        );
        sql_query(flag(false)).execute(&mut f.owner).await?;
    }
    assert_eq!(f.counts().await?, "1 1 1");
    f.db.drop().await
}

/// REQ-VER-012: the rule is checked in the transaction, for new versions only.
#[tokio::test]
async fn a_new_version_must_follow_the_rule_of_the_service() -> TestResult {
    let mut f = fixture().await?;
    let mut old = release(None, None);
    old.version = "old-1".to_owned();
    old.stage = None;
    f.releases
        .register(&f.acme, old.clone())
        .await
        .map_err(|e| format!("{e:?}"))?;
    sql_query("UPDATE services SET version_format = 'semver'")
        .execute(&mut f.owner)
        .await?;
    let mut new = release(None, None);
    new.version = "v2".to_owned();
    let refused = f.releases.register(&f.acme, new).await;
    assert!(
        matches!(&refused, Err(ReleaseError::Invalid { problems, .. }) if problems[0].pointer == "/version"),
        "{refused:?}"
    );
    assert_eq!(f.counts().await?, "1 1 0");
    old.stage = Some("Prod".to_owned());
    let staged = f
        .releases
        .register(&f.acme, old)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(!staged.created);
    assert_eq!(f.counts().await?, "1 1 1");
    f.db.drop().await
}
