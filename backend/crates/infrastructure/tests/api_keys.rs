//! API keys against a real Postgres, as the application role (task T4.3,
//! REQ-KEY-001 to 007): only a hash is stored, authentication by key id and
//! secret, the 20-key limit under concurrent writers, the throttled last use
//! and tenant isolation.

mod common;

use std::time::{Duration, UNIX_EPOCH};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Bool, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::{
    api_keys::{ApiKeyError, ApiKeyRepository, KeyRecord},
    auth::{Principal, UserDirectory},
    projects::{Actor, ActorKind},
    tenants::{NewTenant, TenantRepository},
};
use tracersaurus_domain::{Role, TenantId, TenantName};
use tracersaurus_infrastructure::{
    PgApiKeyRepository, PgTenantRepository, PgUserDirectory,
    db::{self, DbSettings},
};

use common::TestDb;

type TestResult = Result<(), Box<dyn std::error::Error>>;

const SECRET: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567ABCDEFGHIJKLMNOPQRST";

struct Fixture {
    db: TestDb,
    keys: PgApiKeyRepository,
    directory: PgUserDirectory,
    acme: TenantId,
    globex: TenantId,
    alice: String,
    bob: String,
    stranger: String,
}

fn now() -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000)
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
    let directory = PgUserDirectory::new(pool.clone());
    let login = async |tenant: &TenantId, tenant_name: &str, name: &str, subject: &str| {
        directory
            .record_login(
                tenant,
                &Principal {
                    issuer: "https://idp".to_owned(),
                    subject: subject.to_owned(),
                    display_name: name.to_owned(),
                    tenant: TenantName::new(tenant_name).unwrap_or_else(|e| unreachable!("{e}")),
                    role: Role::User,
                },
            )
            .await
            .map_err(|e| format!("{e:?}"))
    };
    let alice = login(&acme, "acme", "Alice", "alice").await?;
    let bob = login(&acme, "acme", "Bob", "bob").await?;
    let stranger = login(&globex, "globex", "Stranger", "stranger").await?;
    Ok(Fixture {
        db,
        keys: PgApiKeyRepository::new(pool),
        directory,
        acme,
        globex,
        alice,
        bob,
        stranger,
    })
}

fn record(id: &str, secret: &str, user: &str, max_active: u32) -> KeyRecord {
    KeyRecord {
        id: id.to_owned(),
        secret: secret.to_owned(),
        user_id: user.to_owned(),
        name: "payments-ci".to_owned(),
        role: Role::User,
        expires_at: now() + Duration::from_secs(90 * 24 * 3600),
        at: now(),
        created_by: Actor {
            kind: ActorKind::User,
            id: user.to_owned(),
            display_name: "Alice".to_owned(),
        },
        max_active,
    }
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

#[derive(QueryableByName)]
struct Hash {
    #[diesel(sql_type = Bool)]
    matches: bool,
}

#[tokio::test]
async fn only_a_hash_of_the_secret_is_stored() -> TestResult {
    let f = fixture().await?;
    let item = f
        .keys
        .create(&f.acme, record("abcdefghijkl", SECRET, &f.alice, 20))
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(item.prefix, "trsk_abcdefghijkl");
    assert_eq!(item.role, Role::User);
    let mut owner = f.db.owner().await?;
    let stored: Hash = sql_query(
        "SELECT key_hash = sha256(convert_to($1, 'UTF8')) AS matches FROM api_keys WHERE id = 'abcdefghijkl'",
    )
    .bind::<Text, _>(SECRET)
    .get_result(&mut owner)
    .await?;
    assert!(stored.matches);
    let leaks: Count =
        sql_query("SELECT count(*) AS n FROM api_keys k WHERE k::text LIKE '%' || $1 || '%'")
            .bind::<Text, _>(SECRET)
            .get_result(&mut owner)
            .await?;
    assert_eq!(leaks.n, 0, "the secret is nowhere in the row");
    f.db.drop().await
}

#[tokio::test]
async fn authentication_needs_the_right_secret_and_a_live_key() -> TestResult {
    let f = fixture().await?;
    f.keys
        .create(&f.acme, record("abcdefghijkl", SECRET, &f.alice, 20))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let owner = f
        .keys
        .authenticate("abcdefghijkl", SECRET, now())
        .await
        .map_err(|e| format!("{e:?}"))?
        .ok_or("rejected")?;
    assert_eq!(owner.tenant_id, f.acme);
    assert_eq!(owner.tenant.as_str(), "acme");
    assert_eq!(owner.user_id, f.alice);
    assert_eq!(owner.subject, "alice");
    assert_eq!(owner.key_id, "abcdefghijkl");
    assert_eq!(owner.key_role, Role::User);
    assert_eq!(owner.owner_role, Role::User);
    let wrong = "B".repeat(52);
    for (id, secret, at, why) in [
        ("abcdefghijkl", wrong.as_str(), now(), "wrong secret"),
        ("zzzzzzzzzzzz", SECRET, now(), "unknown id"),
        (
            "abcdefghijkl",
            SECRET,
            now() + Duration::from_secs(91 * 24 * 3600),
            "expired",
        ),
    ] {
        let answer = f
            .keys
            .authenticate(id, secret, at)
            .await
            .map_err(|e| format!("{e:?}"))?;
        assert!(answer.is_none(), "{why}");
    }
    f.keys
        .revoke(&f.acme, &f.alice, "abcdefghijkl", now())
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert!(
        f.keys
            .authenticate("abcdefghijkl", SECRET, now())
            .await
            .map_err(|e| format!("{e:?}"))?
            .is_none(),
        "revoked"
    );
    f.db.drop().await
}

#[tokio::test]
async fn the_owners_role_is_the_one_of_the_last_login_and_the_last_use_is_throttled() -> TestResult
{
    let f = fixture().await?;
    f.keys
        .create(&f.acme, record("abcdefghijkl", SECRET, &f.alice, 20))
        .await
        .map_err(|e| format!("{e:?}"))?;
    f.directory
        .record_login(
            &f.acme,
            &Principal {
                issuer: "https://idp".to_owned(),
                subject: "alice".to_owned(),
                display_name: "Alice".to_owned(),
                tenant: TenantName::new("acme")?,
                role: Role::Viewer,
            },
        )
        .await
        .map_err(|e| format!("{e:?}"))?;
    let owner = f
        .keys
        .authenticate("abcdefghijkl", SECRET, now())
        .await
        .map_err(|e| format!("{e:?}"))?
        .ok_or("rejected")?;
    assert_eq!(owner.owner_role, Role::Viewer);
    let listed = f
        .keys
        .list(&f.acme, &f.alice, None, 10)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let first = listed[0].last_used_at.ok_or("not recorded")?;
    assert_eq!(first, now());
    // within a minute: unchanged; later: moved
    f.keys
        .authenticate("abcdefghijkl", SECRET, now() + Duration::from_secs(30))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let listed = f
        .keys
        .list(&f.acme, &f.alice, None, 10)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(listed[0].last_used_at, Some(first));
    f.keys
        .authenticate("abcdefghijkl", SECRET, now() + Duration::from_secs(120))
        .await
        .map_err(|e| format!("{e:?}"))?;
    let listed = f
        .keys
        .list(&f.acme, &f.alice, None, 10)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(
        listed[0].last_used_at,
        Some(now() + Duration::from_secs(120))
    );
    f.db.drop().await
}

#[tokio::test]
async fn at_most_the_limit_of_active_keys_even_with_concurrent_creates() -> TestResult {
    let f = fixture().await?;
    let ids = [
        "aaaaaaaaaaaa",
        "bbbbbbbbbbbb",
        "cccccccccccc",
        "dddddddddddd",
    ];
    let results = futures_join(&f, &ids).await;
    let created = results.iter().filter(|r| r.is_ok()).count();
    assert_eq!(created, 2, "{results:?}");
    assert!(
        results
            .iter()
            .filter_map(|r| r.as_ref().err())
            .all(|e| matches!(e, ApiKeyError::Invalid(_)))
    );
    f.db.drop().await
}

async fn futures_join(
    f: &Fixture,
    ids: &[&str; 4],
) -> Vec<Result<tracersaurus_application::api_keys::ApiKeyItem, ApiKeyError>> {
    let make = |n: usize| f.keys.create(&f.acme, record(ids[n], SECRET, &f.alice, 2));
    let (a, b, c, d) = tokio::join!(make(0), make(1), make(2), make(3));
    vec![a, b, c, d]
}

#[tokio::test]
async fn keys_are_isolated_by_owner_and_tenant() -> TestResult {
    let f = fixture().await?;
    f.keys
        .create(&f.acme, record("abcdefghijkl", SECRET, &f.alice, 20))
        .await
        .map_err(|e| format!("{e:?}"))?;
    // another person of the tenant, and a person of another tenant
    assert!(
        f.keys
            .list(&f.acme, &f.bob, None, 10)
            .await
            .map_err(|e| format!("{e:?}"))?
            .is_empty()
    );
    assert!(
        f.keys
            .list(&f.globex, &f.stranger, None, 10)
            .await
            .map_err(|e| format!("{e:?}"))?
            .is_empty()
    );
    for (tenant, user) in [
        (&f.acme, &f.bob),
        (&f.globex, &f.stranger),
        (&f.globex, &f.alice),
    ] {
        assert_eq!(
            f.keys
                .revoke(tenant, user, "abcdefghijkl", now())
                .await
                .err(),
            Some(ApiKeyError::NotFound)
        );
    }
    let still = f
        .keys
        .list(&f.acme, &f.alice, None, 10)
        .await
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(still[0].revoked_at, None);
    // creating for a user of another tenant is refused by the schema
    let error = f
        .keys
        .create(&f.globex, record("zzzzzzzzzzzz", SECRET, &f.alice, 20))
        .await;
    assert!(error.is_err(), "a key for a user of another tenant");
    f.db.drop().await
}
