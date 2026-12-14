//! Use-case tests for API keys (REQ-KEY-001 to 007), against the in-memory store.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, UNIX_EPOCH},
};

use tracersaurus_domain::{Role, TenantId, TenantName, parse_api_key};

use crate::{
    api_keys::{
        ApiKeyError, ApiKeys, KEY_OWNER_MAX_STALENESS, KeyAuthenticator, KeyOwner, NewApiKey,
    },
    auth::{AuthContext, AuthError, AuthMethod},
    ports::{AuditEvent, AuditLog, FixedClock},
    testing::{InMemoryProjects, SequentialKeys},
};

const ACME: &str = "0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f";
const OTHER: &str = "7c1d2e3f-4a5b-4c6d-8e7f-1a2b3c4d5e6f";
const ALICE: &str = "00000000-0000-4000-8000-0000000000a1";
const BOB: &str = "00000000-0000-4000-8000-0000000000b2";

/// 2027-01-15T08:00:00Z.
const NOW: u64 = 1_800_000_000;

#[derive(Default)]
struct Events(Mutex<Vec<AuditEvent>>);

impl AuditLog for Events {
    fn record(&self, event: &AuditEvent) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(event.clone());
    }
}

struct World {
    store: Arc<InMemoryProjects>,
    keys: ApiKeys,
    authenticator: KeyAuthenticator,
    audit: Arc<Events>,
}

fn clock() -> Arc<FixedClock> {
    Arc::new(FixedClock(UNIX_EPOCH + Duration::from_secs(NOW)))
}

fn tenant(id: &str) -> TenantId {
    TenantId::new(id).unwrap_or_else(|e| unreachable!("{e}"))
}

fn session(tenant_id: &str, user: &str, role: Role) -> AuthContext {
    AuthContext {
        method: AuthMethod::Jwt,
        tenant_id: tenant(tenant_id),
        tenant: TenantName::new("acme").unwrap_or_else(|e| unreachable!("{e}")),
        user_id: user.to_owned(),
        subject: format!("sub-{user}"),
        display_name: "Release Manager".to_owned(),
        role,
        api_key_id: None,
    }
}

fn owner(tenant_id: &str, name: &str, user: &str, role: Role) -> KeyOwner {
    KeyOwner {
        tenant_id: tenant(tenant_id),
        tenant: TenantName::new(name).unwrap_or_else(|e| unreachable!("{e}")),
        user_id: user.to_owned(),
        subject: format!("sub-{user}"),
        display_name: "Release Manager".to_owned(),
        key_id: String::new(),
        key_role: role,
        owner_role: role,
        owner_seen_at: UNIX_EPOCH + Duration::from_secs(NOW),
    }
}

fn world() -> World {
    let store = Arc::new(InMemoryProjects::default());
    store.add_key_owner(owner(ACME, "acme", ALICE, Role::User));
    store.add_key_owner(owner(ACME, "acme", BOB, Role::User));
    store.add_key_owner(owner(OTHER, "other", ALICE, Role::User));
    let audit = Arc::new(Events::default());
    World {
        keys: ApiKeys::new(
            store.clone(),
            Arc::new(SequentialKeys::default()),
            clock(),
            audit.clone(),
        ),
        authenticator: KeyAuthenticator::new(store.clone(), clock(), KEY_OWNER_MAX_STALENESS),
        store,
        audit,
    }
}

fn request(name: &str, role: Option<Role>, expires: &str) -> NewApiKey {
    NewApiKey {
        name: name.to_owned(),
        role,
        expires_at: expires.to_owned(),
    }
}

const FUTURE: &str = "2027-06-30T00:00:00Z";

async fn made(w: &World, who: &AuthContext, name: &str) -> (String, String) {
    let created = w
        .keys
        .create(who, request(name, None, FUTURE))
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    (created.item.id, created.key)
}

fn pointers(error: ApiKeyError) -> Vec<String> {
    match error {
        ApiKeyError::Invalid(problems) => problems.into_iter().map(|p| p.pointer).collect(),
        other => unreachable!("{other:?}"),
    }
}

#[tokio::test]
async fn a_key_is_created_once_with_the_callers_role_and_a_prefix_in_the_list() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    let created = w
        .keys
        .create(&alice, request("payments-ci", None, FUTURE))
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(created.item.role, Role::User);
    assert!(parse_api_key(&created.key).is_some(), "{}", created.key);
    assert_eq!(created.item.prefix, format!("trsk_{}", created.item.id));
    assert!(created.key.starts_with(&created.item.prefix));
    let listed = w
        .keys
        .list(&alice, None, 50)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "payments-ci");
    assert!(
        !format!("{listed:?}").contains(created.key.rsplit('_').next().unwrap_or("?")),
        "the secret is never listed"
    );
}

#[tokio::test]
async fn the_role_cannot_exceed_the_owners_and_the_expiry_is_checked() {
    let w = world();
    let viewer = session(ACME, ALICE, Role::Viewer);
    assert_eq!(
        w.keys
            .create(&viewer, request("k", Some(Role::User), FUTURE))
            .await
            .err(),
        Some(ApiKeyError::Forbidden)
    );
    let lower = w
        .keys
        .create(
            &session(ACME, ALICE, Role::User),
            request("ro", Some(Role::Viewer), FUTURE),
        )
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(lower.item.role, Role::Viewer);
    let user = session(ACME, ALICE, Role::User);
    for (expires, name) in [
        ("2027-01-01T00:00:00Z", "past"),
        ("2028-01-16T00:00:00Z", "too far"),
        ("tomorrow", "malformed"),
    ] {
        let error = w
            .keys
            .create(&user, request("k", None, expires))
            .await
            .err()
            .unwrap_or_else(|| unreachable!("{name} was accepted"));
        assert_eq!(pointers(error), ["/expiresAt"], "{name}");
    }
    let edge = w
        .keys
        .create(&user, request("edge", None, "2028-01-15T08:00:00Z"))
        .await;
    assert!(edge.is_ok(), "365 days ahead is allowed");
    let error = w
        .keys
        .create(&user, request(" ", None, FUTURE))
        .await
        .err()
        .unwrap_or_else(|| unreachable!());
    assert_eq!(pointers(error), ["/name"]);
}

#[tokio::test]
async fn a_person_has_at_most_twenty_active_keys() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    let mut first = String::new();
    for n in 0..20 {
        let (id, _) = made(&w, &alice, &format!("key-{n}")).await;
        if n == 0 {
            first = id;
        }
    }
    let error = w
        .keys
        .create(&alice, request("one-too-many", None, FUTURE))
        .await
        .err();
    assert!(matches!(error, Some(ApiKeyError::Invalid(_))), "{error:?}");
    // another person is not affected, and revoking makes room
    made(&w, &session(ACME, BOB, Role::User), "bobs").await;
    w.keys
        .revoke(&alice, &first)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert!(
        w.keys
            .create(&alice, request("fits", None, FUTURE))
            .await
            .is_ok()
    );
}

#[tokio::test]
async fn keys_cannot_manage_keys() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    let (id, key) = made(&w, &alice, "ci").await;
    let by_key = w
        .authenticator
        .authenticate(&key)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(by_key.method, AuthMethod::ApiKey);
    assert_eq!(
        w.keys
            .create(&by_key, request("k", None, FUTURE))
            .await
            .err(),
        Some(ApiKeyError::Forbidden)
    );
    assert_eq!(
        w.keys.list(&by_key, None, 10).await.err(),
        Some(ApiKeyError::Forbidden)
    );
    assert_eq!(
        w.keys.revoke(&by_key, &id).await.err(),
        Some(ApiKeyError::Forbidden)
    );
}

#[tokio::test]
async fn a_person_lists_and_revokes_only_their_own_keys() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    let bob = session(ACME, BOB, Role::User);
    let foreign = session(OTHER, ALICE, Role::User);
    let (id, _) = made(&w, &alice, "mine").await;
    assert!(
        w.keys
            .list(&bob, None, 10)
            .await
            .unwrap_or_default()
            .is_empty()
    );
    assert!(
        w.keys
            .list(&foreign, None, 10)
            .await
            .unwrap_or_default()
            .is_empty()
    );
    assert_eq!(
        w.keys.revoke(&bob, &id).await.err(),
        Some(ApiKeyError::NotFound)
    );
    assert_eq!(
        w.keys.revoke(&foreign, &id).await.err(),
        Some(ApiKeyError::NotFound)
    );
    assert_eq!(
        w.keys.revoke(&alice, "aaaaaaaaaaaa").await.err(),
        Some(ApiKeyError::NotFound)
    );
    assert_eq!(
        w.keys.revoke(&alice, "not an id!").await.err(),
        Some(ApiKeyError::NotFound)
    );
    // revoking twice is fine and keeps the first time
    assert!(w.keys.revoke(&alice, &id).await.is_ok());
    let first = w.keys.list(&alice, None, 10).await.unwrap_or_default()[0].revoked_at;
    assert!(w.keys.revoke(&alice, &id).await.is_ok());
    assert_eq!(
        w.keys.list(&alice, None, 10).await.unwrap_or_default()[0].revoked_at,
        first
    );
    assert!(first.is_some());
}

#[tokio::test]
async fn the_list_pages_newest_first() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    for n in 0..3 {
        made(&w, &alice, &format!("k{n}")).await;
    }
    let rows = w.keys.list(&alice, None, 2).await.unwrap_or_default();
    // limit + 1 rows say there is more; the page itself is the first two
    let names: Vec<&str> = rows.iter().map(|k| k.name.as_str()).collect();
    assert_eq!(names, ["k2", "k1", "k0"]);
    let after = (rows[1].sort_key(), rows[1].id.clone());
    let rest = w
        .keys
        .list(&alice, Some(after), 2)
        .await
        .unwrap_or_default();
    assert_eq!(
        rest.iter().map(|k| k.name.as_str()).collect::<Vec<_>>(),
        ["k0"]
    );
}

#[tokio::test]
async fn a_valid_key_acts_as_its_owner_in_the_owners_tenant() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    let (id, key) = made(&w, &alice, "ci").await;
    let context = w
        .authenticator
        .authenticate(&key)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(context.tenant_id, tenant(ACME));
    assert_eq!(context.user_id, ALICE);
    assert_eq!(context.role, Role::User);
    assert_eq!(context.api_key_id.as_deref(), Some(id.as_str()));
    assert!(w.store.key_last_used(&id).is_some());
}

#[tokio::test]
async fn every_bad_key_is_the_same_401() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    let (id, key) = made(&w, &alice, "ci").await;
    let wrong_secret = format!("{}_{}", &key[..key.rfind('_').unwrap_or(0)], "B".repeat(52));
    let unknown = format!("trsk_aaaaaaaaaaaa_{}", "B".repeat(52));
    for bad in [
        String::new(),
        "not a key".to_owned(),
        wrong_secret,
        unknown,
        key.to_uppercase(),
    ] {
        assert_eq!(
            w.authenticator.authenticate(&bad).await.err(),
            Some(AuthError::Unauthorized),
            "{bad:?}"
        );
    }
    w.keys
        .revoke(&alice, &id)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(
        w.authenticator.authenticate(&key).await.err(),
        Some(AuthError::Unauthorized),
        "revoked"
    );
}

#[tokio::test]
async fn an_expired_key_is_a_401() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    let (_, key) = made(&w, &alice, "ci").await;
    let later = KeyAuthenticator::new(
        w.store.clone(),
        Arc::new(FixedClock(
            UNIX_EPOCH + Duration::from_secs(NOW + 200 * 24 * 3600),
        )),
        Duration::from_secs(u64::MAX / 4),
    );
    assert_eq!(
        later.authenticate(&key).await.err(),
        Some(AuthError::Unauthorized)
    );
}

#[tokio::test]
async fn a_demoted_owner_means_a_demoted_key_and_a_stale_owner_means_no_key() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    let (_, key) = made(&w, &alice, "ci").await;
    w.store.set_owner_role(ALICE, Role::Viewer);
    let context = w
        .authenticator
        .authenticate(&key)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(context.role, Role::Viewer);
    // a viewer key of a user owner stays a viewer
    w.store.set_owner_role(ALICE, Role::User);
    let ro = w
        .keys
        .create(&alice, request("ro", Some(Role::Viewer), FUTURE))
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let context = w
        .authenticator
        .authenticate(&ro.key)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    assert_eq!(context.role, Role::Viewer);
    // the owner was last seen 31 days ago
    w.store.set_owner_seen(
        ALICE,
        UNIX_EPOCH + Duration::from_secs(NOW - 31 * 24 * 3600),
    );
    assert_eq!(
        w.authenticator.authenticate(&key).await.err(),
        Some(AuthError::Unauthorized)
    );
    w.store.set_owner_seen(
        ALICE,
        UNIX_EPOCH + Duration::from_secs(NOW - 29 * 24 * 3600),
    );
    assert!(w.authenticator.authenticate(&key).await.is_ok());
}

#[tokio::test]
async fn a_key_of_the_dev_tenant_is_not_valid() {
    let w = world();
    let dev_user = "00000000-0000-4000-8000-0000000000d3";
    let mut dev_owner = owner(OTHER, "other", dev_user, Role::User);
    dev_owner.tenant = TenantName::dev();
    w.store.add_key_owner(dev_owner);
    let (_, key) = made(&w, &session(OTHER, dev_user, Role::User), "dev-key").await;
    assert_eq!(
        w.authenticator.authenticate(&key).await.err(),
        Some(AuthError::Unauthorized)
    );
}

#[tokio::test]
async fn creating_and_revoking_are_audited_without_the_secret() {
    let w = world();
    let alice = session(ACME, ALICE, Role::User);
    let (id, key) = made(&w, &alice, "ci").await;
    w.keys
        .revoke(&alice, &id)
        .await
        .unwrap_or_else(|e| unreachable!("{e:?}"));
    let events = w
        .audit
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(events.len(), 2);
    let text = format!("{events:?}");
    assert!(text.contains(&id));
    assert!(
        !text.contains(key.rsplit('_').next().unwrap_or("?")),
        "{text}"
    );
}
