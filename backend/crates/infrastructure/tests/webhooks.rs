//! Webhooks against a real Postgres, as the application role (ADR 0028,
//! REQ-WHK-001, 004, 008, 009 and 011): row-level security, limits, deliveries
//! and jobs stored with the stage event, the purges, the change history and the
//! way back of the migration.

mod common;

use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl, SimpleAsyncConnection};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::FixedClock,
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    releases::{NewRelease, Releases},
    stage_events::{NewStageEvent, StageEvents},
    tenants::{NewTenant, TenantRepository},
    webhooks::{
        DeliveryState, WebhookChange, WebhookError, WebhookItem, WebhookRecord, WebhookRepository,
    },
};
use tracersaurus_domain::{
    DeliveryFailure, EventKind, Role, TenantId, TenantName, WebhookAddress, WebhookEventType,
    unix_micros,
};
use tracersaurus_infrastructure::{
    PgProjectRepository, PgReleaseRepository, PgStageEventRepository, PgTenantRepository,
    PgWebhookRepository, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ALL: [WebhookEventType; 3] = [
    WebhookEventType::Recorded,
    WebhookEventType::RolledBack,
    WebhookEventType::Corrected,
];
const ADDRESS: &str = "https://hooks.example.com/t/top-secret";
const NOWHERE: &str = "00000000-0000-4000-8000-0000000000ff";

#[derive(QueryableByName)]
struct Line {
    #[diesel(sql_type = Text)]
    line: String,
}

struct Fixture {
    db: TestDb,
    pool: db::Pool,
    webhooks: PgWebhookRepository,
    releases: Releases,
    events: StageEvents,
    acme: AuthContext,
    globex: AuthContext,
    project: String,
    /// The owner of the tables, to see and change rows of every tenant.
    owner: AsyncPgConnection,
}

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000)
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

fn failed<E: std::fmt::Debug>(error: E) -> String {
    format!("{error:?}")
}

/// An owner who is no superuser, so that row-level security binds it.
async fn ordinary_owner(db: &TestDb) -> Result<String, Box<dyn std::error::Error>> {
    let role = format!("owner_{}", db.name);
    db.owner()
        .await?
        .batch_execute(&format!(
            "CREATE ROLE {role} LOGIN PASSWORD 'test' NOSUPERUSER CREATEROLE;
             ALTER DATABASE {} OWNER TO {role};",
            db.name
        ))
        .await?;
    let (_, host_and_db) = db.url.rsplit_once('@').ok_or("no user in the URL")?;
    Ok(format!("postgres://{role}:test@{host_and_db}"))
}

async fn fixture() -> Result<Fixture, Box<dyn std::error::Error>> {
    migrated_by(TestDb::create().await?, None).await
}

async fn migrated_by(
    db: TestDb,
    owner_url: Option<String>,
) -> Result<Fixture, Box<dyn std::error::Error>> {
    db::migrate(owner_url.as_deref().unwrap_or(&db.url)).await?;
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
            .map_err(failed)?;
        ids.push(created.id);
    }
    let globex = ids.pop().ok_or("no tenant")?;
    let acme = ids.pop().ok_or("no tenant")?;
    let project = project(&pool, &acme, "shop").await?;
    let clock = Arc::new(FixedClock(now()));
    let owner = db.owner().await?;
    Ok(Fixture {
        webhooks: PgWebhookRepository::new(pool.clone()),
        releases: Releases::new(
            Arc::new(PgReleaseRepository::new(pool.clone())),
            clock.clone(),
            Arc::new(TracingAuditLog),
        ),
        // Later than the releases, so that a rollback comes after them.
        events: StageEvents::new(
            Arc::new(PgStageEventRepository::new(pool.clone())),
            Arc::new(FixedClock(now() + Duration::from_secs(60))),
            Arc::new(TracingAuditLog),
        ),
        acme: context(acme, "acme")?,
        globex: context(globex, "globex")?,
        project,
        pool,
        db,
        owner,
    })
}

async fn project(
    pool: &db::Pool,
    tenant: &TenantId,
    name: &str,
) -> Result<String, Box<dyn std::error::Error>> {
    Ok(PgProjectRepository::new(pool.clone())
        .create(
            tenant,
            ProjectRecord {
                name: name.to_owned(),
                description: None,
                labels: vec![],
                stages: vec!["prod".to_owned()],
                actor: actor(),
                at: now(),
            },
        )
        .await
        .map_err(failed)?
        .project
        .id)
}

impl Fixture {
    async fn lines(&mut self, query: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let rows: Vec<Line> = sql_query(query).load(&mut self.owner).await?;
        Ok(rows.into_iter().map(|r| r.line).collect())
    }

    async fn line(&mut self, query: &str) -> Result<String, Box<dyn std::error::Error>> {
        Ok(self.lines(query).await?.join(";"))
    }

    fn record(&self, project: &str, name: &str, events: &[WebhookEventType]) -> WebhookRecord {
        WebhookRecord {
            project_id: project.to_owned(),
            name: name.to_owned(),
            address: WebhookAddress::parse(ADDRESS).unwrap_or_else(|e| unreachable!("{e}")),
            events: events.to_vec(),
            active: true,
            actor: actor(),
            at: now(),
        }
    }

    async fn hook(
        &self,
        name: &str,
        events: &[WebhookEventType],
    ) -> Result<WebhookItem, Box<dyn std::error::Error>> {
        let record = self.record(&self.project, name, events);
        Ok(self
            .webhooks
            .create(&self.acme.tenant_id, record)
            .await
            .map_err(failed)?)
    }

    /// `registerRelease` for `orders <version>` at prod; the version's ID.
    async fn release(&self, version: &str) -> Result<String, Box<dyn std::error::Error>> {
        let input = NewRelease {
            project: "shop".to_owned(),
            service: "orders".to_owned(),
            version: version.to_owned(),
            stage: Some("prod".to_owned()),
            ..NewRelease::default()
        };
        Ok(self
            .releases
            .register(&self.acme, input)
            .await
            .map_err(failed)?
            .version
            .id)
    }

    /// `recordStageEvent` at the stage of the version's first event.
    async fn event(
        &mut self,
        version: &str,
        key: &str,
        kind: EventKind,
        supersedes_release: bool,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let first = self
            .line(&format!(
                "SELECT stage_id || ' ' || id AS line FROM stage_events \
                 WHERE service_version_id = '{version}' AND kind = 'released' \
                   AND supersedes IS NULL"
            ))
            .await?;
        let (stage, release) = first.split_once(' ').ok_or("no release")?;
        let input = NewStageEvent {
            stage_id: stage.to_owned(),
            kind,
            planned_date: (kind == EventKind::Planned).then(|| "2027-04-01".to_owned()),
            actual_at: None,
            reason: (supersedes_release || kind == EventKind::RolledBack)
                .then(|| "entered wrongly".to_owned()),
            supersedes: supersedes_release.then(|| release.to_owned()),
        };
        self.events
            .record(&self.acme, version, Some(key), input)
            .await
            .map_err(failed)?;
        Ok(())
    }

    /// `type state error` of every delivery, oldest first by event.
    async fn delivered(&mut self) -> Result<Vec<String>, Box<dyn std::error::Error>> {
        self.lines(
            "SELECT concat_ws(' ', d.type, d.state, d.last_error) AS line \
             FROM webhook_deliveries d JOIN stage_events e ON e.id = d.stage_event_id \
             ORDER BY e.recorded_at, d.type",
        )
        .await
    }

    async fn counts(&mut self) -> Result<String, Box<dyn std::error::Error>> {
        self.line(
            "SELECT (SELECT count(*) FROM stage_events) || ' ' \
             || (SELECT count(*) FROM webhooks) || ' ' \
             || (SELECT count(*) FROM webhook_deliveries) || ' ' \
             || (SELECT count(*) FROM jobs WHERE kind = 'deliver_webhook') AS line",
        )
        .await
    }
}

#[tokio::test]
async fn req_whk_001_both_tables_are_closed_to_other_tenants() -> TestResult {
    let mut f = fixture().await?;
    let hook = f.hook("relay", &ALL).await?;
    f.release("1.0.0").await?;
    assert_eq!(db::lint_schema(&f.db.url).await?, Vec::<String>::new());
    let globex = f.globex.tenant_id.clone();
    let acme = f.acme.tenant_id.clone();
    for table in ["webhooks", "webhook_deliveries"] {
        for (tenant, expected) in [(&acme, "1"), (&globex, "0")] {
            let seen: Line = db::with_tenant(&f.pool, tenant, move |conn| {
                Box::pin(async move {
                    sql_query(format!("SELECT count(*)::text AS line FROM {table}"))
                        .get_result(conn)
                        .await
                })
            })
            .await?;
            assert_eq!(seen.line, expected, "{table}");
        }
        let forced = f
            .line(&format!(
                "SELECT (relrowsecurity AND relforcerowsecurity)::text AS line \
                 FROM pg_class WHERE relname = '{table}'"
            ))
            .await?;
        assert_eq!(forced, "true", "{table}");
    }
    // Another tenant can neither write a row for acme nor point at its webhook.
    let tenant = acme.as_str().to_owned();
    let insert = format!(
        "INSERT INTO webhook_deliveries (tenant_id, webhook_id, stage_event_id, type, created_at) \
         SELECT '{tenant}', webhook_id, stage_event_id, type, now() FROM webhook_deliveries"
    );
    let refused = db::with_tenant(&f.pool, &globex, move |conn| {
        Box::pin(async move {
            conn.batch_execute(&format!(
                "INSERT INTO webhooks (tenant_id, project_id, name, url, host, url_changed_at, \
                   events, created_at, created_by_kind, created_by_id, created_by_name) \
                 VALUES ('{tenant}', '{NOWHERE}', 'x', 'https://a.example/x', 'a.example', now(), \
                   '{{release.recorded}}', now(), 'user', 'u', 'u')"
            ))
            .await
        })
    })
    .await;
    assert!(refused.is_err());
    let copied = db::with_tenant(&f.pool, &globex, move |conn| {
        Box::pin(async move { conn.batch_execute(&insert).await })
    })
    .await;
    assert!(copied.is_ok(), "nothing is visible to copy");
    assert_eq!(f.counts().await?, "1 1 1 1");

    // The repository answers for another tenant as for nothing.
    assert_eq!(
        f.webhooks.get(&globex, &hook.id).await.map_err(failed)?,
        None
    );
    assert_eq!(
        f.webhooks.list(&globex, &f.project, None, 10).await,
        Err(WebhookError::NotFound)
    );
    assert_eq!(
        f.webhooks.delete(&globex, &hook.id).await,
        Err(WebhookError::NotFound)
    );
    let change = WebhookChange {
        name: Some("taken".to_owned()),
        address: None,
        events: None,
        active: None,
        actor: actor(),
        at: now(),
    };
    assert_eq!(
        f.webhooks
            .update(&globex, &hook.id, &hook.etag(), change)
            .await,
        Err(WebhookError::NotFound)
    );
    assert_eq!(
        f.webhooks
            .deliveries(&globex, &hook.id, UNIX_EPOCH, None, 10)
            .await
            .map_err(failed)?,
        vec![]
    );
    let record = f.record(&f.project, "theirs", &ALL);
    assert_eq!(
        f.webhooks.create(&globex, record).await,
        Err(WebhookError::NotFound)
    );
    assert_eq!(f.counts().await?, "1 1 1 1");
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_001_the_store_keeps_five_names_and_checks_the_etag() -> TestResult {
    let f = fixture().await?;
    let tenant = f.acme.tenant_id.clone();
    let webhooks = Arc::new(f.webhooks.clone());
    let mut tasks = Vec::new();
    for n in 0..8 {
        let (webhooks, tenant) = (webhooks.clone(), tenant.clone());
        let record = f.record(&f.project, &format!("relay-{n}"), &ALL);
        tasks.push(tokio::spawn(async move {
            webhooks.create(&tenant, record).await
        }));
    }
    let mut made = Vec::new();
    let mut refused = 0;
    for task in tasks {
        match task.await? {
            Ok(webhook) => made.push(webhook),
            Err(WebhookError::TooMany) => refused += 1,
            Err(other) => return Err(failed(other).into()),
        }
    }
    assert_eq!((made.len(), refused), (5, 3));
    made.sort_by(|a, b| a.name.cmp(&b.name));
    let first = &made[0];
    assert_eq!(first.host, "hooks.example.com");
    assert_eq!(first.events, ALL.to_vec());
    assert_eq!(
        (first.active, first.paused_at, first.updated_at),
        (true, None, None)
    );
    assert_eq!(first.created_by, actor());

    let listed = f
        .webhooks
        .list(&tenant, &f.project, None, 2)
        .await
        .map_err(failed)?;
    assert_eq!(listed, made[..3].to_vec());
    let after = Some((made[1].name.clone(), made[1].id.clone()));
    let rest = f
        .webhooks
        .list(&tenant, &f.project, after, 10)
        .await
        .map_err(failed)?;
    assert_eq!(rest, made[2..].to_vec());

    let change = |name: Option<&str>, active| WebhookChange {
        name: name.map(str::to_owned),
        address: None,
        events: None,
        active,
        actor: actor(),
        at: now() + Duration::from_secs(5),
    };
    assert_eq!(
        f.webhooks
            .update(&tenant, &first.id, "\"1\"", change(None, Some(false)))
            .await,
        Err(WebhookError::PreconditionFailed)
    );
    assert_eq!(
        f.webhooks
            .update(
                &tenant,
                &first.id,
                &first.etag(),
                change(Some(&made[1].name), None)
            )
            .await,
        Err(WebhookError::NameTaken)
    );
    let off = f
        .webhooks
        .update(
            &tenant,
            &first.id,
            &first.etag(),
            change(Some("zulu"), Some(false)),
        )
        .await
        .map_err(failed)?;
    assert_eq!((off.name.as_str(), off.active), ("zulu", false));
    assert_ne!(off.etag(), first.etag());
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_004_both_write_paths_store_a_delivery_and_its_job() -> TestResult {
    let mut f = fixture().await?;
    f.hook("relay", &ALL).await?;
    f.hook("releases only", &[WebhookEventType::Recorded])
        .await?;
    let off = f.hook("off", &ALL).await?;
    let change = WebhookChange {
        name: None,
        address: None,
        events: None,
        active: Some(false),
        actor: actor(),
        at: now(),
    };
    f.webhooks
        .update(&f.acme.tenant_id, &off.id, &off.etag(), change)
        .await
        .map_err(failed)?;

    let version = f.release("1.0.0").await?;
    assert_eq!(f.counts().await?, "1 3 2 2");
    // A repeated call stores nothing.
    f.release("1.0.0").await?;
    assert_eq!(f.counts().await?, "1 3 2 2");
    let job = f
        .lines(
            "SELECT concat_ws(' ', j.status, j.max_attempts, \
               (SELECT string_agg(k, ',') FROM jsonb_object_keys(j.payload) k), \
               (d.tenant_id = j.tenant_id)) AS line \
             FROM jobs j JOIN webhook_deliveries d ON d.id::text = j.payload ->> 'deliveryId'",
        )
        .await?;
    assert_eq!(job, ["queued 10 deliveryId t", "queued 10 deliveryId t"]);

    f.event(&version, "rolled-back-1", EventKind::RolledBack, false)
        .await?;
    f.event(&version, "rolled-back-1", EventKind::RolledBack, false)
        .await?;
    let second = f.release("1.1.0").await?;
    f.event(&second, "correction-1", EventKind::Planned, true)
        .await?;
    assert_eq!(
        f.delivered().await?,
        [
            "release.recorded waiting",
            "release.recorded waiting",
            "release.recorded waiting",
            "release.recorded waiting",
            "release.corrected waiting",
            "release.rolledBack waiting",
        ]
    );
    assert_eq!(f.counts().await?, "4 3 6 6");
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_004_without_the_delivery_there_is_no_event() -> TestResult {
    let mut f = fixture().await?;
    f.hook("relay", &ALL).await?;
    f.owner
        .batch_execute(
            "ALTER TABLE jobs ADD CONSTRAINT no_delivery CHECK (kind <> 'deliver_webhook')",
        )
        .await?;
    assert!(f.release("1.0.0").await.is_err());
    assert_eq!(f.counts().await?, "0 1 0 0");
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_004_beyond_1000_waiting_ones_a_delivery_is_stored_as_failed() -> TestResult {
    let mut f = fixture().await?;
    let hook = f.hook("relay", &ALL).await?;
    f.release("1.0.0").await?;
    f.owner
        .batch_execute(
            "INSERT INTO webhook_deliveries (tenant_id, webhook_id, stage_event_id, type, \
               created_at) \
             SELECT d.tenant_id, d.webhook_id, d.stage_event_id, d.type, d.created_at \
             FROM webhook_deliveries d, generate_series(1, 998)",
        )
        .await?;
    f.release("1.0.1").await?;
    f.release("1.0.2").await?;
    let states = f
        .lines(
            "SELECT concat_ws(' ', state, last_error, count(*), \
               count(finished_at)) AS line FROM webhook_deliveries \
             GROUP BY state, last_error ORDER BY 1",
        )
        .await?;
    assert_eq!(states, ["failed queueFull 1 1", "waiting 1000 0"]);
    let jobs = f
        .line("SELECT count(*)::text AS line FROM jobs WHERE kind = 'deliver_webhook'")
        .await?;
    assert_eq!(jobs, "2", "no job for the failed one");
    let listed = f
        .webhooks
        .deliveries(&f.acme.tenant_id, &hook.id, UNIX_EPOCH, None, 2000)
        .await
        .map_err(failed)?;
    assert!(
        listed.iter().any(|d| d.state == DeliveryState::Failed
            && d.last_error == Some(DeliveryFailure::QueueFull))
    );
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_008_deliveries_are_listed_newest_first_and_purged_after_30_days() -> TestResult {
    let mut f = fixture().await?;
    let hook = f.hook("relay", &ALL).await?;
    f.release("1.0.0").await?;
    f.release("1.0.1").await?;
    f.release("1.0.2").await?;
    // One of 31 days ago with an old finished job, one of today that got 503,
    // and one still waiting.
    f.owner
        .batch_execute(
            "WITH numbered AS (
               SELECT id, row_number() OVER (ORDER BY id) AS n FROM webhook_deliveries)
             UPDATE webhook_deliveries d SET
               created_at = CASE numbered.n WHEN 1 THEN now() - INTERVAL '31 days'
                                 WHEN 2 THEN now() - INTERVAL '1 minute' ELSE now() END,
               state = CASE numbered.n WHEN 3 THEN 'waiting' ELSE 'failed' END,
               attempts = CASE numbered.n WHEN 3 THEN 0 ELSE 10 END,
               last_status_code = CASE numbered.n WHEN 3 THEN NULL ELSE 503 END,
               last_error = CASE numbered.n WHEN 3 THEN NULL ELSE 'status' END,
               finished_at = CASE numbered.n WHEN 3 THEN NULL ELSE now() END
             FROM numbered WHERE d.id = numbered.id;
             UPDATE jobs j SET status = 'done', updated_at = now() - INTERVAL '8 days'
               FROM webhook_deliveries d
               WHERE d.id::text = j.payload ->> 'deliveryId' AND d.created_at < now() - INTERVAL '30 days';
             UPDATE jobs j SET status = 'failed'
               FROM webhook_deliveries d
               WHERE d.id::text = j.payload ->> 'deliveryId' AND d.state = 'failed' AND j.status = 'queued';
             INSERT INTO jobs (tenant_id, kind, payload, status, updated_at)
               SELECT tenant_id, 'parse_sbom', '{}', 'done', now() - INTERVAL '90 days' FROM webhooks;",
        )
        .await?;
    let tenant = f.acme.tenant_id.clone();
    let all = f
        .webhooks
        .deliveries(&tenant, &hook.id, UNIX_EPOCH, None, 10)
        .await
        .map_err(failed)?;
    assert_eq!(all.len(), 3);
    assert!(all.windows(2).all(|w| w[0].created_at >= w[1].created_at));
    assert_eq!(all[1].last_status_code, Some(503));
    assert_eq!(all[1].attempts, 10);
    let after = Some((unix_micros(all[0].created_at), all[0].id.clone()));
    let next = f
        .webhooks
        .deliveries(&tenant, &hook.id, UNIX_EPOCH, after, 10)
        .await
        .map_err(failed)?;
    assert_eq!(next, all[1..].to_vec());
    let since = all[1].created_at;
    let recent = f
        .webhooks
        .deliveries(&tenant, &hook.id, since, None, 10)
        .await
        .map_err(failed)?;
    assert_eq!(recent.len(), 2);

    let purge = |rows: i32| {
        let pool = f.pool.clone();
        let tenant = tenant.clone();
        async move {
            db::with_tenant(&pool, &tenant, move |conn| {
                Box::pin(async move {
                    sql_query(format!(
                        "SELECT purge_webhook_deliveries({rows})::text AS line"
                    ))
                    .get_result::<Line>(conn)
                    .await
                })
            })
            .await
            .map(|l| l.line)
        }
    };
    assert!(purge(0).await.is_err());
    assert_eq!(purge(1).await?, "1");
    assert_eq!(purge(100).await?, "1");
    assert_eq!(purge(100).await?, "0");
    assert_eq!(f.counts().await?, "3 1 2 2");
    let other = f
        .line("SELECT count(*)::text AS line FROM jobs WHERE kind = 'parse_sbom'")
        .await?;
    assert_eq!(other, "1", "SBOM jobs are not its business");
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_009_deleting_a_webhook_or_a_project_leaves_nothing_behind() -> TestResult {
    let mut f = fixture().await?;
    let hook = f.hook("relay", &ALL).await?;
    let other = project(&f.pool, &f.acme.tenant_id, "other").await?;
    let record = f.record(&other, "relay", &ALL);
    f.webhooks
        .create(&f.acme.tenant_id, record)
        .await
        .map_err(failed)?;
    f.release("1.0.0").await?;
    assert_eq!(f.counts().await?, "1 2 1 1");
    f.webhooks
        .delete(&f.acme.tenant_id, &hook.id)
        .await
        .map_err(failed)?;
    assert_eq!(f.counts().await?, "1 1 0 0");

    f.hook("again", &ALL).await?;
    f.release("1.0.1").await?;
    assert_eq!(f.counts().await?, "2 2 1 1");
    f.owner
        .batch_execute("UPDATE projects SET archived = true WHERE name = 'shop'")
        .await?;
    let tag = f
        .line(&format!(
            "SELECT '\"' || (extract(epoch from coalesce(updated_at, created_at)) * 1000000)::bigint \
             || '\"' AS line FROM projects WHERE id = '{}'",
            f.project
        ))
        .await?;
    PgProjectRepository::new(f.pool.clone())
        .delete(&f.acme.tenant_id, &f.project, &tag)
        .await
        .map_err(failed)?;
    assert_eq!(f.counts().await?, "0 1 0 0");
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_011_the_history_shows_the_change_and_never_the_address() -> TestResult {
    let mut f = fixture().await?;
    let hook = f.hook("relay", &ALL).await?;
    let change = WebhookChange {
        name: None,
        address: Some(
            WebhookAddress::parse("https://hooks.example.com/t/other-secret").map_err(failed)?,
        ),
        events: None,
        active: None,
        actor: actor(),
        at: now() + Duration::from_secs(60),
    };
    f.webhooks
        .update(&f.acme.tenant_id, &hook.id, &hook.etag(), change)
        .await
        .map_err(failed)?;
    // What the worker counts is no change of the webhook.
    f.owner
        .batch_execute("UPDATE webhooks SET failures_in_a_row = 2")
        .await?;
    let history = f
        .lines(
            "SELECT concat_ws(' | ', operation, subject, \
               (SELECT string_agg(k, ',' ORDER BY k) FROM jsonb_object_keys(changes) k)) AS line \
             FROM change_log WHERE entity = 'webhook' ORDER BY id",
        )
        .await?;
    assert_eq!(
        history,
        [
            "create | shop relay | active,events,host,name,url_changed_at",
            "update | shop relay | url_changed_at",
        ]
    );
    let everything = f
        .line("SELECT string_agg(to_jsonb(c)::text, ' ') AS line FROM change_log c")
        .await?;
    assert!(!everything.contains("secret"), "{everything}");
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_004_the_migration_goes_back_and_forth_for_an_ordinary_owner() -> TestResult {
    let database = TestDb::create().await?;
    let owner_url = ordinary_owner(&database).await?;
    let mut f = migrated_by(database, Some(owner_url.clone())).await?;
    let down = include_str!("../../../migrations/2027-01-07-000000_webhooks/down.sql");
    let up = include_str!("../../../migrations/2027-01-07-000000_webhooks/up.sql");
    f.hook("relay", &ALL).await?;
    f.release("1.0.0").await?;
    let mut owner = AsyncPgConnection::establish(&owner_url).await?;
    owner.batch_execute(down).await?;
    let left = f
        .line(
            "SELECT concat_ws(' ', to_regclass('webhooks') IS NULL, \
               to_regclass('webhook_deliveries') IS NULL, \
               (SELECT count(*) FROM jobs), \
               (SELECT relforcerowsecurity FROM pg_class WHERE relname = 'jobs')) AS line",
        )
        .await?;
    assert_eq!(left, "t t 0 t");
    // The old functions work again: history is written without the new schema.
    project(&f.pool, &f.acme.tenant_id, "other").await?;
    owner.batch_execute(up).await?;
    assert_eq!(db::lint_schema(&f.db.url).await?, Vec::<String>::new());
    f.hook("relay", &ALL).await?;
    f.release("1.0.1").await?;
    assert_eq!(f.counts().await?, "2 1 1 1");
    drop(owner);
    f.db.drop().await
}
