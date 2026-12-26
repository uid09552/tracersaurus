//! Use-case tests for webhooks (REQ-WHK-001 to 004, 008 and 009), against the
//! in-memory repository.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tracersaurus_domain::{Role, TenantId, TenantName, WebhookPolicy};

use crate::{
    auth::{AuthContext, AuthMethod},
    ports::{AuditEvent, AuditLog, Clock},
    projects::{NewProject, ProjectPatch, Projects},
    releases::{NewRelease, Releases},
    testing::InMemoryProjects,
    webhooks::{
        DeliveryItem, DeliveryState, NewWebhook, SigningSecret, SigningSecrets, WebhookError,
        WebhookPatch, Webhooks,
    },
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";
const URL: &str = "https://hooks.example.com/t/top-secret";

#[derive(Default)]
struct Events(Mutex<Vec<AuditEvent>>);

impl AuditLog for Events {
    fn record(&self, event: &AuditEvent) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event.clone());
    }
}

struct Time(Mutex<SystemTime>);

impl Time {
    fn pass(&self, days: u64) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) +=
            Duration::from_secs(days * 24 * 3600);
    }
}

impl Clock for Time {
    fn now(&self) -> SystemTime {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct Keys;

impl SigningSecrets for Keys {
    fn secret(&self, _: &TenantId, webhook_id: &str) -> Option<SigningSecret> {
        Some(SigningSecret::new(format!("whsec_{webhook_id}")))
    }
}

fn context(tenant: &str, name: &str) -> AuthContext {
    AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: TenantId::new(tenant).unwrap_or_else(|_| unreachable!()),
        tenant: TenantName::new(name).unwrap_or_else(|_| unreachable!()),
        user_id: format!("user-in-{name}"),
        subject: "sub".to_owned(),
        display_name: "Release Manager".to_owned(),
        role: Role::User,
        api_key_id: None,
    }
}

fn me() -> AuthContext {
    context(ACME, "acme")
}

struct World {
    projects: Projects,
    releases: Releases,
    webhooks: Webhooks,
    off: Webhooks,
    audit: Arc<Events>,
    clock: Arc<Time>,
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    let clock = Arc::new(Time(Mutex::new(
        UNIX_EPOCH + Duration::from_secs(1_800_000_000),
    )));
    let audit = Arc::new(Events::default());
    let policy = WebhookPolicy::new(&["hooks.example.com".to_owned()], &[])
        .unwrap_or_else(|e| unreachable!("{e}"));
    let webhooks = |policy: WebhookPolicy| {
        Webhooks::new(
            store.clone(),
            Arc::new(policy),
            Arc::new(Keys),
            clock.clone(),
            audit.clone(),
        )
    };
    World {
        projects: Projects::new(store.clone(), clock.clone(), Arc::new(Events::default())),
        releases: Releases::new(store.clone(), clock.clone(), Arc::new(Events::default())),
        webhooks: webhooks(policy),
        off: webhooks(WebhookPolicy::default()),
        audit,
        clock,
    }
}

async fn project(w: &World, name: &str) -> String {
    w.projects
        .create(
            &me(),
            NewProject {
                name: name.to_owned(),
                description: None,
                labels: vec![],
                stages: Some(vec!["prod".to_owned()]),
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .project
        .id
}

fn new(name: &str) -> NewWebhook {
    NewWebhook {
        name: name.to_owned(),
        url: URL.to_owned(),
        events: vec!["release.recorded".to_owned()],
        active: None,
    }
}

async fn create(w: &World, project: &str, name: &str) -> String {
    w.webhooks
        .create(&me(), project, new(name))
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .webhook
        .id
}

async fn release(w: &World, version: &str) {
    w.releases
        .register(
            &me(),
            NewRelease {
                project: "shop".to_owned(),
                service: "orders".to_owned(),
                version: version.to_owned(),
                stage: Some("prod".to_owned()),
                ..NewRelease::default()
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
}

fn pointers<T: std::fmt::Debug>(result: Result<T, WebhookError>) -> Vec<String> {
    match result {
        Err(WebhookError::Invalid(p)) => p.into_iter().map(|p| p.pointer).collect(),
        other => vec![format!("not Invalid: {other:?}")],
    }
}

#[tokio::test]
async fn req_whk_002_the_secret_is_given_once_and_the_address_never() {
    let w = world();
    let shop = project(&w, "shop").await;
    let made = w
        .webhooks
        .create(&me(), &shop, new("relay"))
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert!(made.secret.expose().starts_with("whsec_"));
    assert_eq!(made.webhook.host, "hooks.example.com");
    assert!(made.webhook.active);
    let listed = w.webhooks.list(&me(), &shop, None, 50).await;
    let shown = format!("{made:?} {listed:?}");
    assert!(!shown.contains("top-secret"), "{shown}");
    assert!(!shown.contains("whsec_"), "{shown}");
    let audit = format!("{:?}", w.audit.0.lock().map(|a| a.clone()));
    assert!(audit.contains("webhook"), "{audit}");
    for secret in ["top-secret", "hooks.example.com", "whsec_"] {
        assert!(!audit.contains(secret), "{audit}");
    }
}

#[tokio::test]
async fn req_whk_001_an_api_key_reads_and_changes_nothing() {
    let w = world();
    let shop = project(&w, "shop").await;
    let id = create(&w, &shop, "relay").await;
    let key = AuthContext {
        method: AuthMethod::ApiKey,
        api_key_id: Some("abc".to_owned()),
        ..me()
    };
    assert_eq!(
        w.webhooks.create(&key, &shop, new("two")).await.err(),
        Some(WebhookError::Forbidden)
    );
    assert_eq!(
        w.webhooks
            .update(&key, &id, Some("\"1\""), WebhookPatch::default())
            .await
            .err(),
        Some(WebhookError::Forbidden)
    );
    assert_eq!(
        w.webhooks.delete(&key, &id).await,
        Err(WebhookError::Forbidden)
    );
    assert!(w.webhooks.get(&key, &id).await.is_ok());
    assert!(w.webhooks.list(&key, &shop, None, 50).await.is_ok());
    assert!(w.webhooks.deliveries(&key, &id, None, 50).await.is_ok());
}

#[tokio::test]
async fn req_whk_001_another_tenant_finds_nothing() {
    let w = world();
    let shop = project(&w, "shop").await;
    let id = create(&w, &shop, "relay").await;
    let them = context(OTHER, "globex");
    let not_found = Some(WebhookError::NotFound);
    assert_eq!(
        w.webhooks.create(&them, &shop, new("x")).await.err(),
        not_found
    );
    // Also while webhooks are off: the answer says nothing about the project.
    assert_eq!(w.off.create(&them, &shop, new("x")).await.err(), not_found);
    assert_eq!(
        w.webhooks.list(&them, &shop, None, 50).await.err(),
        not_found
    );
    assert_eq!(w.webhooks.get(&them, &id).await.err(), not_found);
    assert_eq!(
        w.webhooks
            .update(&them, &id, Some("\"1\""), WebhookPatch::default())
            .await
            .err(),
        not_found
    );
    assert_eq!(w.webhooks.delete(&them, &id).await.err(), not_found);
    assert_eq!(
        w.webhooks.deliveries(&them, &id, None, 50).await.err(),
        not_found
    );
    assert!(w.webhooks.get(&me(), &id).await.is_ok());
}

#[tokio::test]
async fn req_whk_001_limits_and_archived_projects() {
    let w = world();
    let shop = project(&w, "shop").await;
    for n in 1..=4 {
        create(&w, &shop, &format!("relay-{n}")).await;
    }
    assert_eq!(
        w.webhooks.create(&me(), &shop, new("relay-1")).await.err(),
        Some(WebhookError::NameTaken)
    );
    create(&w, &shop, "relay-5").await;
    assert_eq!(
        w.webhooks.create(&me(), &shop, new("relay-6")).await.err(),
        Some(WebhookError::TooMany)
    );
    let old = project(&w, "old").await;
    let etag = w
        .projects
        .get(&me(), &old)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .etag();
    w.projects
        .update(
            &me(),
            &old,
            Some(&etag),
            ProjectPatch {
                archived: Some(true),
                ..ProjectPatch::default()
            },
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(
        w.webhooks.create(&me(), &old, new("relay")).await.err(),
        Some(WebhookError::ProjectArchived)
    );
}

#[tokio::test]
async fn req_whk_003_refused_input_and_webhooks_that_are_off() {
    let w = world();
    let shop = project(&w, "shop").await;
    assert_eq!(
        w.off.create(&me(), &shop, new("relay")).await.err(),
        Some(WebhookError::Disabled)
    );
    let bad = NewWebhook {
        name: " x".to_owned(),
        url: "http://hooks.example.com/top-secret".to_owned(),
        events: vec!["release.recorded".to_owned(), "nope".to_owned()],
        active: None,
    };
    let result = w.webhooks.create(&me(), &shop, bad).await;
    assert!(!format!("{result:?}").contains("top-secret"), "{result:?}");
    assert_eq!(pointers(result), ["/name", "/url", "/events/1"]);
    for events in [
        vec![],
        vec!["release.recorded".to_owned(), "release.recorded".to_owned()],
    ] {
        let input = NewWebhook {
            events,
            ..new("relay")
        };
        let result = w.webhooks.create(&me(), &shop, input).await;
        assert_eq!(pointers(result), ["/events"]);
    }
}

#[tokio::test]
async fn req_whk_001_a_change_needs_the_etag_and_a_field() {
    let w = world();
    let shop = project(&w, "shop").await;
    let id = create(&w, &shop, "relay").await;
    let etag = w
        .webhooks
        .get(&me(), &id)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
        .etag();
    let off = || WebhookPatch {
        active: Some(false),
        ..WebhookPatch::default()
    };
    let update = |etag: Option<&str>, patch: WebhookPatch| {
        let (w, id, etag) = (&w, id.clone(), etag.map(str::to_owned));
        async move { w.webhooks.update(&me(), &id, etag.as_deref(), patch).await }
    };
    assert_eq!(
        update(None, off()).await.err(),
        Some(WebhookError::PreconditionRequired)
    );
    assert_eq!(
        update(Some("*"), off()).await.err(),
        Some(WebhookError::BadIfMatch)
    );
    assert_eq!(
        update(Some("\"1\""), off()).await.err(),
        Some(WebhookError::PreconditionFailed)
    );
    assert_eq!(
        pointers(update(Some(&etag), WebhookPatch::default()).await),
        [""]
    );
    let changed = update(Some(&etag), off())
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert!(!changed.active);
    assert_ne!(changed.etag(), etag);
    assert_eq!(changed.host, "hooks.example.com");
    assert_eq!(w.webhooks.delete(&me(), &id).await, Ok(()));
    assert_eq!(
        w.webhooks.get(&me(), &id).await.err(),
        Some(WebhookError::NotFound)
    );
}

async fn listed(w: &World, id: &str) -> Vec<DeliveryItem> {
    w.webhooks
        .deliveries(&me(), id, None, 50)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"))
}

#[tokio::test]
async fn req_whk_008_deliveries_of_the_last_30_days_newest_first() {
    let w = world();
    let shop = project(&w, "shop").await;
    let id = create(&w, &shop, "relay").await;
    release(&w, "1.0.0").await;
    w.clock.pass(2);
    release(&w, "2.0.0").await;
    let both = listed(&w, &id).await;
    assert_eq!(both.len(), 2);
    assert!(both[0].created_at > both[1].created_at);
    assert_eq!(both[0].state, DeliveryState::Waiting);
    w.clock.pass(29);
    assert_eq!(listed(&w, &id).await.len(), 1);
    assert_eq!(
        w.webhooks
            .deliveries(&me(), &id, Some(("x".to_owned(), id.clone())), 50)
            .await
            .err(),
        Some(WebhookError::BadCursor)
    );
}
