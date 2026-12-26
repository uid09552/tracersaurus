//! The delivery scenarios of REQ-WHK-005 to 008
//! (`docs/requirements/features/webhooks-delivery.feature`): the worker against
//! a real Postgres and a local TLS receiver. The receivers listen on loopback,
//! which the address policy refuses, so the fake network answers each lookup
//! with a public address and connects that to loopback.

#[path = "../../../crates/infrastructure/tests/common/mod.rs"]
mod common;

use std::{
    collections::HashMap,
    future::Future,
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, StatusCode, Uri},
};
use diesel::{QueryableByName, sql_query, sql_types::Text};
use diesel_async::{AsyncPgConnection, RunQueryDsl, SimpleAsyncConnection};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use tokio::{net::TcpStream, sync::oneshot};
use tracersaurus_application::{
    auth::{AuthContext, AuthMethod},
    ports::{Clock, FixedClock},
    projects::{Actor, ActorKind, ProjectRecord, ProjectRepository},
    releases::{NewRelease, Releases},
    sboms::{SbomFormat, SbomHeader, Sboms},
    tenants::{NewTenant, TenantRepository},
    webhooks::{
        SigningSecrets, WebhookChange, WebhookItem, WebhookRecord, WebhookRepository, Webhooks,
    },
};
use tracersaurus_domain::{
    Role, TenantId, TenantName, WebhookAddress, WebhookEventType, WebhookPolicy,
};
use tracersaurus_infrastructure::{
    DeliveryWorker, PgProjectRepository, PgReleaseRepository, PgSbomRepository, PgTenantRepository,
    PgWebhookRepository, Retention, SbomWorker, SystemClock, TracingAuditLog,
    db::{self, DbSettings},
};

use common::TestDb;

use crate::{
    tls_testing::{CA, OTHER_CA, roots, serve_tls},
    webhook_sender::{HttpWebhookSender, Network},
    webhooks::{DerivedSecrets, base64_decode},
};

type TestResult = Result<(), Box<dyn std::error::Error>>;
type Boxed = Box<dyn std::error::Error>;
type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What the lookup of a receiver answers.
const PUBLIC: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));
const KEY: [u8; 32] = [7; 32];
const SECRET_PATH: &str = "/t/top-secret";

fn failed<E: std::fmt::Debug>(error: E) -> String {
    format!("{error:?}")
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Answers lookups from a table and connects public addresses to loopback.
#[derive(Default)]
struct FakeNetwork {
    names: HashMap<String, IpAddr>,
    dialled: Mutex<Vec<SocketAddr>>,
    looked_up: Mutex<Vec<String>>,
}

impl Network for FakeNetwork {
    fn resolve<'a>(&'a self, host: &'a str, port: u16) -> Fut<'a, io::Result<Vec<SocketAddr>>> {
        lock(&self.looked_up).push(host.to_owned());
        let ip = self.names.get(host).copied().unwrap_or(PUBLIC);
        Box::pin(async move { Ok(vec![SocketAddr::new(ip, port)]) })
    }

    fn connect(&self, address: SocketAddr) -> Fut<'_, io::Result<TcpStream>> {
        lock(&self.dialled).push(address);
        Box::pin(TcpStream::connect((Ipv4Addr::LOCALHOST, address.port())))
    }
}

#[derive(Clone)]
enum Answer {
    Status(u16),
    Redirect(&'static str),
    Hang,
}

struct Seen {
    path: String,
    headers: HeaderMap,
    body: Vec<u8>,
}

#[derive(Clone)]
struct Receiver {
    port: u16,
    answer: Arc<Mutex<Answer>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Receiver {
    async fn start(answer: Answer) -> Result<Self, Boxed> {
        let answer = Arc::new(Mutex::new(answer));
        let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
        let (now, log) = (answer.clone(), seen.clone());
        let app = Router::new().fallback(move |uri: Uri, headers: HeaderMap, body: Bytes| {
            let (answer, log) = (lock(&now).clone(), log.clone());
            async move {
                lock(&log).push(Seen {
                    path: uri.path().to_owned(),
                    headers,
                    body: body.to_vec(),
                });
                let mut headers = HeaderMap::new();
                let status = match answer {
                    Answer::Status(status) => status,
                    Answer::Redirect(to) => {
                        headers.insert("location", axum::http::HeaderValue::from_static(to));
                        302
                    }
                    Answer::Hang => {
                        std::future::pending::<()>().await;
                        500
                    }
                };
                let status =
                    StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
                (status, headers, "an answer nobody reads")
            }
        });
        let port = serve_tls(app).await?.port();
        Ok(Self { port, answer, seen })
    }

    fn url(&self) -> String {
        format!("https://localhost:{}{SECRET_PATH}", self.port)
    }

    fn requests(&self) -> usize {
        lock(&self.seen).len()
    }

    fn now_answers(&self, answer: Answer) {
        *lock(&self.answer) = answer;
    }
}

#[derive(QueryableByName)]
struct Line {
    #[diesel(sql_type = Text)]
    line: String,
}

struct Tenant {
    context: AuthContext,
    project: String,
}

struct Fixture {
    db: TestDb,
    pool: db::Pool,
    webhooks: PgWebhookRepository,
    releases: Releases,
    acme: Tenant,
    globex: Tenant,
    owner: AsyncPgConnection,
}

fn context(tenant: TenantId, name: &str) -> Result<AuthContext, Boxed> {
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

fn actor() -> Actor {
    Actor {
        kind: ActorKind::User,
        id: "u-1".to_owned(),
        display_name: "Release Manager".to_owned(),
    }
}

impl Fixture {
    async fn new() -> Result<Self, Boxed> {
        let db = TestDb::create().await?;
        db::migrate(&db.url).await?;
        let pool = db::pool(&DbSettings {
            url: db.app_url().await?,
            pool_size: 16,
            connect_timeout: Duration::from_secs(5),
        })?;
        let mut owner = db.owner().await?;
        sql_query(format!("GRANT tracersaurus_worker TO app_{}", db.name))
            .execute(&mut owner)
            .await?;
        let acme = Self::tenant(&pool, "acme").await?;
        let globex = Self::tenant(&pool, "globex").await?;
        Ok(Self {
            webhooks: PgWebhookRepository::new(pool.clone()),
            releases: Releases::new(
                Arc::new(PgReleaseRepository::new(pool.clone())),
                Arc::new(SystemClock),
                Arc::new(TracingAuditLog),
            ),
            acme,
            globex,
            owner,
            pool,
            db,
        })
    }

    async fn tenant(pool: &db::Pool, name: &str) -> Result<Tenant, Boxed> {
        let id = PgTenantRepository::new(pool.clone())
            .create(&NewTenant {
                name: TenantName::new(name)?,
                display_name: None,
            })
            .await
            .map_err(failed)?
            .id;
        let project = PgProjectRepository::new(pool.clone())
            .create(
                &id,
                ProjectRecord {
                    name: "shop".to_owned(),
                    description: None,
                    labels: vec![],
                    stages: vec!["prod".to_owned()],
                    actor: actor(),
                    at: SystemClock.now(),
                },
            )
            .await
            .map_err(failed)?
            .project
            .id;
        Ok(Tenant {
            context: context(id, name)?,
            project,
        })
    }

    async fn hook(&self, tenant: &Tenant, name: &str, url: &str) -> Result<WebhookItem, Boxed> {
        let record = WebhookRecord {
            project_id: tenant.project.clone(),
            name: name.to_owned(),
            address: WebhookAddress::parse(url)?,
            events: vec![WebhookEventType::Recorded],
            active: true,
            actor: actor(),
            at: SystemClock.now(),
        };
        Ok(self
            .webhooks
            .create(&tenant.context.tenant_id, record)
            .await
            .map_err(failed)?)
    }

    /// `registerRelease` for `orders <version>` at prod; the version's ID.
    async fn release(&self, tenant: &Tenant, version: &str) -> Result<String, Boxed> {
        let input = NewRelease {
            project: "shop".to_owned(),
            service: "orders".to_owned(),
            version: version.to_owned(),
            stage: Some("prod".to_owned()),
            ..NewRelease::default()
        };
        Ok(self
            .releases
            .register(&tenant.context, input)
            .await
            .map_err(failed)?
            .version
            .id)
    }

    async fn line(&mut self, query: &str) -> Result<String, Boxed> {
        let rows: Vec<Line> = sql_query(query).load(&mut self.owner).await?;
        Ok(rows
            .into_iter()
            .map(|r| r.line)
            .collect::<Vec<_>>()
            .join(";"))
    }

    /// `state attempts status error` of every delivery of the webhook.
    async fn deliveries(&mut self, hook: &WebhookItem) -> Result<String, Boxed> {
        self.line(&format!(
            "SELECT concat_ws(' ', state, attempts, last_status_code, last_error) AS line \
             FROM webhook_deliveries WHERE webhook_id = '{}' ORDER BY created_at, id",
            hook.id
        ))
        .await
    }

    async fn jobs(&mut self) -> Result<String, Boxed> {
        self.line(
            "SELECT status || ' ' || count(*) AS line FROM jobs \
             WHERE kind = 'deliver_webhook' GROUP BY status ORDER BY status",
        )
        .await
    }

    /// The pauses before the next attempts are over.
    async fn due_now(&mut self) -> Result<(), Boxed> {
        self.owner
            .batch_execute("UPDATE jobs SET run_after = now() WHERE status = 'queued'")
            .await?;
        Ok(())
    }

    fn worker_with(
        &self,
        network: Arc<FakeNetwork>,
        allowed: &[String],
        trusted: &str,
        timeout: Duration,
    ) -> Result<DeliveryWorker, Boxed> {
        let sender = HttpWebhookSender::new(
            WebhookPolicy::new(allowed, &[])?,
            DerivedSecrets::new(Some(KEY.to_vec())),
            roots(trusted)?,
            network,
            timeout,
        )
        .ok_or("no roots")?;
        Ok(DeliveryWorker::new(self.pool.clone(), Arc::new(sender)))
    }

    /// A worker whose operator allows the receivers.
    fn worker(
        &self,
        network: Arc<FakeNetwork>,
        receivers: &[&Receiver],
    ) -> Result<DeliveryWorker, Boxed> {
        self.worker_with(network, &allowed(receivers), CA, Duration::from_secs(10))
    }
}

fn allowed(receivers: &[&Receiver]) -> Vec<String> {
    receivers
        .iter()
        .map(|r| format!("localhost:{}", r.port))
        .chain(["hooks.example.com".to_owned()])
        .collect()
}

/// Every job that is due now.
async fn drain(worker: &DeliveryWorker) -> Result<(), Boxed> {
    while worker.run_once().await.map_err(failed)? {}
    Ok(())
}

/// Waits until `done`, at most ten seconds.
async fn until(mut done: impl AsyncFnMut() -> Result<bool, Boxed>) -> TestResult {
    let started = Instant::now();
    while !done().await? {
        assert!(started.elapsed() < Duration::from_secs(10), "timed out");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

#[tokio::test]
async fn req_whk_005_the_receiver_can_check_the_signature() -> TestResult {
    let mut f = Fixture::new().await?;
    let receiver = Receiver::start(Answer::Status(204)).await?;
    let hook = f.hook(&f.acme, "relay", &receiver.url()).await?;
    f.release(&f.acme, "2.5.0").await?;
    let network = Arc::new(FakeNetwork::default());
    let worker = f.worker(network.clone(), &[&receiver])?;
    let before = SystemClock.now().duration_since(std::time::UNIX_EPOCH)?;
    drain(&worker).await?;

    assert_eq!(f.deliveries(&hook).await?, "succeeded 1 204");
    assert_eq!(f.jobs().await?, "done 1");
    assert_eq!(worker.stats().succeeded(), 1);
    assert_eq!(
        *lock(&network.dialled),
        [SocketAddr::new(PUBLIC, receiver.port)]
    );
    let delivery = f
        .line("SELECT id::text AS line FROM webhook_deliveries")
        .await?;
    {
        let seen = lock(&receiver.seen);
        let request = seen.first().ok_or("nothing sent")?;
        assert_eq!(seen.len(), 1);
        assert_eq!(request.path, SECRET_PATH);
        let header = |name: &str| {
            request
                .headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_owned()
        };
        assert_eq!(header("host"), format!("localhost:{}", receiver.port));
        assert_eq!(header("content-type"), "application/json");
        assert_eq!(header("webhook-id"), delivery);
        let timestamp: u64 = header("webhook-timestamp").parse()?;
        assert!(timestamp >= before.as_secs() && timestamp <= before.as_secs() + 30);

        let secret = DerivedSecrets::new(Some(KEY.to_vec()))
            .secret(&f.acme.context.tenant_id, &hook.id)
            .ok_or("no secret")?;
        let key = secret
            .expose()
            .strip_prefix("whsec_")
            .and_then(base64_decode)
            .ok_or("not a secret")?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&key)?;
        mac.update(format!("{delivery}.{timestamp}.").as_bytes());
        mac.update(&request.body);
        let sent = header("webhook-signature");
        let sent = sent.strip_prefix("v1,").and_then(base64_decode);
        assert_eq!(sent, Some(mac.finalize().into_bytes().to_vec()));

        let body: serde_json::Value = serde_json::from_slice(&request.body)?;
        assert_eq!(body["type"], "release.recorded");
        assert_eq!(body["data"]["project"]["name"], "shop");
        assert_eq!(body["data"]["service"]["name"], "orders");
        assert_eq!(body["data"]["serviceVersion"]["version"], "2.5.0");
        assert_eq!(body["data"]["stage"]["name"], "prod");
        assert_eq!(body["data"]["event"]["kind"], "released");
        assert_eq!(body["timestamp"], body["data"]["event"]["recordedAt"]);
        assert!(!String::from_utf8_lossy(&request.body).contains("Release Manager"));
    }
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_006_a_webhook_that_is_switched_off() -> TestResult {
    let mut f = Fixture::new().await?;
    let receiver = Receiver::start(Answer::Status(200)).await?;
    let hook = f.hook(&f.acme, "relay", &receiver.url()).await?;
    f.release(&f.acme, "1.0.0").await?;
    let change = WebhookChange {
        name: None,
        address: None,
        events: None,
        active: Some(false),
        actor: actor(),
        at: SystemClock.now(),
    };
    f.webhooks
        .update(&f.acme.context.tenant_id, &hook.id, &hook.etag(), change)
        .await
        .map_err(failed)?;
    let network = Arc::new(FakeNetwork::default());
    let worker = f.worker(network.clone(), &[&receiver])?;
    drain(&worker).await?;

    assert_eq!(f.deliveries(&hook).await?, "failed 0 switchedOff");
    assert_eq!(f.jobs().await?, "done 1");
    assert_eq!(receiver.requests(), 0);
    assert!(lock(&network.looked_up).is_empty());
    assert_eq!(worker.stats().failed(), 1);
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_006_a_webhook_pauses_itself() -> TestResult {
    let mut f = Fixture::new().await?;
    let receiver = Receiver::start(Answer::Status(500)).await?;
    let hook = f.hook(&f.acme, "relay", &receiver.url()).await?;
    let worker = f.worker(Arc::new(FakeNetwork::default()), &[&receiver])?;
    let state = "SELECT concat_ws(' ', active::text, failures_in_a_row, \
                 (paused_at IS NOT NULL)::text, (updated_at IS NOT NULL)::text) AS line \
                 FROM webhooks";
    // Each release is one delivery at its last attempt.
    let last_attempt = async |f: &mut Fixture, version: &str| -> TestResult {
        f.release(&f.acme, version).await?;
        f.owner
            .batch_execute("UPDATE webhook_deliveries SET attempts = 9 WHERE state = 'waiting'")
            .await?;
        drain(&worker).await
    };
    last_attempt(&mut f, "1.0.0").await?;
    last_attempt(&mut f, "1.0.1").await?;
    assert_eq!(f.line(state).await?, "true 2 false false");
    // A success in between starts the count again.
    receiver.now_answers(Answer::Status(200));
    last_attempt(&mut f, "1.0.2").await?;
    assert_eq!(f.line(state).await?, "true 0 false false");
    receiver.now_answers(Answer::Status(500));
    last_attempt(&mut f, "1.0.3").await?;
    last_attempt(&mut f, "1.0.4").await?;
    assert_eq!(f.line(state).await?, "true 2 false false");
    let entries = "SELECT count(*)::text AS line FROM change_log WHERE entity = 'webhook'";
    let before = f.line(entries).await?;
    last_attempt(&mut f, "1.0.5").await?;

    assert_eq!(f.line(state).await?, "false 3 true true");
    assert_eq!(before, "1", "counting failures is not a change to record");
    assert_eq!(f.line(entries).await?, "2");
    let pause = f
        .line(
            "SELECT concat_ws(' ', actor_name, changes::text) AS line FROM change_log \
             WHERE entity = 'webhook' AND operation = 'update'",
        )
        .await?;
    assert!(pause.starts_with("system "), "{pause}");
    assert!(pause.contains("paused_at") && !pause.contains("top-secret"));
    let now = f
        .webhooks
        .get(&f.acme.context.tenant_id, &hook.id)
        .await
        .map_err(failed)?
        .ok_or("gone")?;
    assert_ne!(now.etag(), hook.etag());
    // A paused webhook records no new deliveries, and nothing more is sent.
    let requests = receiver.requests();
    f.release(&f.acme, "1.0.6").await?;
    drain(&worker).await?;
    assert_eq!(receiver.requests(), requests);
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_006_a_receiver_that_is_down() -> TestResult {
    let mut f = Fixture::new().await?;
    let receiver = Receiver::start(Answer::Status(503)).await?;
    let hook = f.hook(&f.acme, "relay", &receiver.url()).await?;
    f.release(&f.acme, "1.0.0").await?;
    let worker = f.worker(Arc::new(FakeNetwork::default()), &[&receiver])?;
    let mut pauses = Vec::new();
    for attempt in 1..=10 {
        drain(&worker).await?;
        assert_eq!(receiver.requests(), attempt);
        if attempt < 10 {
            assert_eq!(
                f.deliveries(&hook).await?,
                format!("waiting {attempt} 503 status")
            );
            pauses.push(
                f.line(
                    "SELECT extract(epoch from run_after - updated_at)::int::text AS line \
                     FROM jobs WHERE kind = 'deliver_webhook'",
                )
                .await?,
            );
            f.due_now().await?;
        }
    }
    assert_eq!(
        pauses,
        [
            "30", "60", "120", "240", "480", "960", "1920", "3600", "3600"
        ]
    );
    assert_eq!(f.deliveries(&hook).await?, "failed 10 503 status");
    assert_eq!(f.jobs().await?, "failed 1");
    let finished = f
        .line("SELECT (finished_at IS NOT NULL)::text AS line FROM webhook_deliveries")
        .await?;
    assert_eq!(finished, "true");
    assert_eq!((worker.stats().retried(), worker.stats().failed()), (9, 1));
    // The same delivery under the same ID every time.
    let ids: std::collections::HashSet<_> = lock(&receiver.seen)
        .iter()
        .filter_map(|r| r.headers.get("webhook-id").cloned())
        .collect();
    assert_eq!(ids.len(), 1);
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_006_a_hanging_receiver_does_not_block_others() -> TestResult {
    let mut f = Fixture::new().await?;
    let hanging = Receiver::start(Answer::Hang).await?;
    let healthy = Receiver::start(Answer::Status(200)).await?;
    let stuck = f.hook(&f.globex, "stuck", &hanging.url()).await?;
    for n in 0..50 {
        f.release(&f.globex, &format!("1.0.{n}")).await?;
    }
    let relay = f.hook(&f.acme, "relay", &healthy.url()).await?;
    let sboms = Sboms::new(
        Arc::new(PgSbomRepository::new(f.pool.clone())),
        Arc::new(TracingAuditLog),
    );
    let version = f.release(&f.acme, "2.0.0").await?;
    sboms
        .upload(
            &f.acme.context,
            &version,
            "application/vnd.cyclonedx+json",
            br#"{"bomFormat":"CycloneDX","specVersion":"1.5","components":[]}"#.to_vec(),
            |_| {
                Ok(SbomHeader {
                    format: SbomFormat::Cyclonedx,
                    spec_version: "1.5".to_owned(),
                })
            },
        )
        .await
        .map_err(failed)?;

    let deliveries = f.worker_with(
        Arc::new(FakeNetwork::default()),
        &allowed(&[&hanging, &healthy]),
        CA,
        Duration::from_secs(5),
    )?;
    let parser = SbomWorker::new(f.pool.clone());
    let (stop, stopped) = oneshot::channel::<()>();
    let (stop_parser, parser_stopped) = oneshot::channel::<()>();
    let sending = tokio::spawn({
        let deliveries = deliveries.clone();
        async move {
            deliveries
                .run(async {
                    let _ = stopped.await;
                })
                .await;
        }
    });
    let parsing = async {
        parser
            .run(async {
                let _ = parser_stopped.await;
            })
            .await;
    };
    let checking = async {
        let pool = f.pool.clone();
        let tenant = f.acme.context.tenant_id.clone();
        until(async || {
            let status: Line = db::with_tenant(&pool, &tenant, |conn| {
                Box::pin(async move {
                    sql_query(
                        "SELECT (SELECT status FROM sboms) || ' ' \
                         || (SELECT state FROM webhook_deliveries) AS line",
                    )
                    .get_result(conn)
                    .await
                })
            })
            .await?;
            Ok(status.line == "parsed succeeded")
        })
        .await?;
        let _ = stop_parser.send(());
        Ok::<_, Boxed>(())
    };
    let (_, checked) = tokio::join!(parsing, checking);
    checked?;
    assert_eq!(healthy.requests(), 1);
    assert_eq!(hanging.requests(), 1, "one request per webhook at a time");
    let done = f
        .line(&format!(
            "SELECT count(*)::text AS line FROM webhook_deliveries \
             WHERE webhook_id = '{}' AND state <> 'waiting'",
            stuck.id
        ))
        .await?;
    assert_eq!(done, "0");
    assert_eq!(f.deliveries(&relay).await?, "succeeded 1 200");
    // Stopping waits for the request on its way, which times out.
    let _ = stop.send(());
    sending.await?;
    let timed_out = f
        .line(
            "SELECT concat_ws(' ', attempts, last_error) AS line FROM webhook_deliveries \
             WHERE attempts > 0 AND state = 'waiting'",
        )
        .await?;
    assert_eq!(timed_out, "1 timeout");
    f.db.drop().await
}

/// Design, "Load": 8 at a time, at most 2 of one tenant.
#[tokio::test]
async fn req_whk_006_a_worker_sends_eight_at_a_time_and_two_of_a_tenant() -> TestResult {
    let mut f = Fixture::new().await?;
    let hanging = Receiver::start(Answer::Hang).await?;
    let mut tenants = Vec::new();
    for name in ["one", "two", "three", "four", "five"] {
        let tenant = Fixture::tenant(&f.pool, name).await?;
        for hook in ["a", "b", "c"] {
            f.hook(&tenant, hook, &hanging.url()).await?;
        }
        f.release(&tenant, "1.0.0").await?;
        tenants.push(tenant);
    }
    let worker = f.worker_with(
        Arc::new(FakeNetwork::default()),
        &allowed(&[&hanging]),
        CA,
        Duration::from_secs(3),
    )?;
    let (stop, stopped) = oneshot::channel::<()>();
    let sending = tokio::spawn(async move {
        worker
            .run(async {
                let _ = stopped.await;
            })
            .await;
    });
    until(async || Ok(hanging.requests() == 8)).await?;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(hanging.requests(), 8);
    let most = f
        .line(
            "SELECT max(n)::text AS line FROM (SELECT count(*) AS n FROM jobs \
             WHERE status = 'running' GROUP BY tenant_id) t",
        )
        .await?;
    assert_eq!(most, "2");
    let _ = stop.send(());
    sending.await?;
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_007_an_allowed_name_that_points_inside() -> TestResult {
    let mut f = Fixture::new().await?;
    let hook = f
        .hook(&f.acme, "relay", "https://hooks.example.com/t/top-secret")
        .await?;
    for (n, ip) in [
        "127.0.0.1",
        "169.254.169.254",
        "10.0.0.5",
        "::ffff:127.0.0.1",
        "fd00:ec2::254",
    ]
    .into_iter()
    .enumerate()
    {
        f.release(&f.acme, &format!("1.0.{n}")).await?;
        let mut network = FakeNetwork::default();
        network
            .names
            .insert("hooks.example.com".to_owned(), ip.parse()?);
        let network = Arc::new(network);
        let worker = f.worker(network.clone(), &[])?;
        drain(&worker).await?;
        assert_eq!(*lock(&network.looked_up), ["hooks.example.com"], "{ip}");
        assert!(lock(&network.dialled).is_empty(), "{ip}");
        let last = f
            .line(
                "SELECT concat_ws(' ', state, last_status_code, last_error) AS line \
                 FROM webhook_deliveries ORDER BY created_at DESC LIMIT 1",
            )
            .await?;
        assert_eq!(last, "waiting addressNotAllowed", "{ip}");
        f.owner
            .batch_execute("DELETE FROM jobs; UPDATE webhook_deliveries SET state = 'failed'")
            .await?;
    }
    assert_eq!(f.deliveries(&hook).await?.split(';').count(), 5);
    f.db.drop().await
}

/// Design, rule 6: a narrowed allowlist also stops existing webhooks.
#[tokio::test]
async fn req_whk_007_a_host_that_is_no_longer_allowed_is_not_looked_up() -> TestResult {
    let mut f = Fixture::new().await?;
    let hook = f
        .hook(&f.acme, "relay", "https://gone.example.net/x")
        .await?;
    f.release(&f.acme, "1.0.0").await?;
    let network = Arc::new(FakeNetwork::default());
    drain(&f.worker(network.clone(), &[])?).await?;
    assert!(lock(&network.looked_up).is_empty());
    assert_eq!(f.deliveries(&hook).await?, "waiting 1 addressNotAllowed");
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_007_redirects_are_not_followed() -> TestResult {
    let mut f = Fixture::new().await?;
    let receiver = Receiver::start(Answer::Redirect("https://other.example.net/")).await?;
    let hook = f.hook(&f.acme, "relay", &receiver.url()).await?;
    f.release(&f.acme, "1.0.0").await?;
    let network = Arc::new(FakeNetwork::default());
    let mut hosts = allowed(&[&receiver]);
    hosts.push("other.example.net".to_owned());
    drain(&f.worker_with(network.clone(), &hosts, CA, Duration::from_secs(10))?).await?;

    assert_eq!(f.deliveries(&hook).await?, "waiting 1 302 redirect");
    assert_eq!(receiver.requests(), 1);
    assert_eq!(*lock(&network.looked_up), ["localhost"]);
    f.db.drop().await
}

/// REQ-WHK-005: only an answer of success within the time counts, and only from
/// a server whose certificate verifies.
#[tokio::test]
async fn req_whk_005_timeouts_untrusted_certificates_and_closed_ports_fail() -> TestResult {
    let mut f = Fixture::new().await?;
    let hanging = Receiver::start(Answer::Hang).await?;
    let fine = Receiver::start(Answer::Status(200)).await?;
    let network = Arc::new(FakeNetwork::default());
    for (tenant_version, url, trusted, expected) in [
        ("1.0.0", hanging.url(), CA, "waiting 1 timeout"),
        (
            "1.0.1",
            fine.url(),
            OTHER_CA,
            "waiting 1 certificateNotTrusted",
        ),
        (
            "1.0.2",
            "https://localhost:1/x".to_owned(),
            CA,
            "waiting 1 connectionFailed",
        ),
    ] {
        let hook = f.hook(&f.acme, tenant_version, &url).await?;
        f.release(&f.acme, tenant_version).await?;
        let mut hosts = allowed(&[&hanging, &fine]);
        hosts.push("localhost:1".to_owned());
        let worker = f.worker_with(network.clone(), &hosts, trusted, Duration::from_millis(500))?;
        drain(&worker).await?;
        assert_eq!(f.deliveries(&hook).await?, expected);
        f.webhooks
            .delete(&f.acme.context.tenant_id, &hook.id)
            .await
            .map_err(failed)?;
    }
    assert_eq!(fine.requests(), 0);
    f.db.drop().await
}

#[tokio::test]
async fn req_whk_008_see_what_was_sent() -> TestResult {
    let mut f = Fixture::new().await?;
    let receiver = Receiver::start(Answer::Status(503)).await?;
    let hook = f.hook(&f.acme, "relay", &receiver.url()).await?;
    f.release(&f.acme, "1.0.0").await?;
    f.owner
        .batch_execute(
            "UPDATE webhook_deliveries SET created_at = now() - INTERVAL '31 days', \
               state = 'failed'; \
             UPDATE jobs SET status = 'done', updated_at = now() - INTERVAL '8 days'",
        )
        .await?;
    f.release(&f.acme, "1.0.1").await?;
    drain(&f.worker(Arc::new(FakeNetwork::default()), &[&receiver])?).await?;

    let retention = Retention::webhook_deliveries(f.pool.clone());
    while retention.remove_batch(1).await? > 0 {}
    let list = Webhooks::new(
        Arc::new(f.webhooks.clone()),
        Arc::new(WebhookPolicy::default()),
        Arc::new(DerivedSecrets::new(None)),
        Arc::new(FixedClock(SystemClock.now())),
        Arc::new(TracingAuditLog),
    )
    .deliveries(&f.acme.context, &hook.id, None, 10)
    .await
    .map_err(failed)?;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].last_status_code, Some(503));
    let left = f
        .line("SELECT count(*)::text AS line FROM webhook_deliveries")
        .await?;
    assert_eq!(left, "1", "the old one is deleted, not only hidden");
    assert_eq!(f.jobs().await?, "queued 1");
    f.db.drop().await
}
