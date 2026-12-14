//! API keys in Postgres (task T4.3, ADR 0007).
//!
//! Only `sha256(secret)` is stored, computed by Postgres, so the secret is
//! never written anywhere. A key's tenant is found through `api_key_index`
//! (public id to tenant, nothing else); the key row itself is read only inside
//! the tenant transaction, under row-level security. Every failed
//! authentication does the same work, so the answer time does not tell an
//! unknown id from a wrong secret.

use std::{future::Future, pin::Pin, time::SystemTime};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{BigInt, Bool, Nullable, Text},
};
use diesel_async::{RunQueryDsl, futures_util::FutureExt};
use tracersaurus_application::{
    api_keys::{ApiKeyError, ApiKeyItem, ApiKeyRepository, KeyGenerator, KeyOwner, KeyRecord},
    projects::{Actor, ActorKind},
};
use tracersaurus_domain::{FieldProblem, ID_LEN, Role, TenantId, TenantName, base32, key_prefix};

use crate::{
    db::{self, DbError, Pool},
    sqltime::{from_micros, micros},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The columns of a key.
const KEY: &str = "k.id AS id, k.name AS name, k.role AS role, \
    (extract(epoch from k.created_at) * 1000000)::bigint AS created_at, \
    k.created_by_kind AS created_by_kind, k.created_by_id AS created_by_id, \
    k.created_by_name AS created_by_name, \
    (extract(epoch from k.expires_at) * 1000000)::bigint AS expires_at, \
    (extract(epoch from k.last_used_at) * 1000000)::bigint AS last_used_at, \
    (extract(epoch from k.revoked_at) * 1000000)::bigint AS revoked_at";

#[derive(QueryableByName)]
struct KeyRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    name: String,
    #[diesel(sql_type = Text)]
    role: String,
    #[diesel(sql_type = BigInt)]
    created_at: i64,
    #[diesel(sql_type = Text)]
    created_by_kind: String,
    #[diesel(sql_type = Text)]
    created_by_id: String,
    #[diesel(sql_type = Text)]
    created_by_name: String,
    #[diesel(sql_type = BigInt)]
    expires_at: i64,
    #[diesel(sql_type = Nullable<BigInt>)]
    last_used_at: Option<i64>,
    #[diesel(sql_type = Nullable<BigInt>)]
    revoked_at: Option<i64>,
}

fn role(text: &str) -> Role {
    Role::parse(text).unwrap_or(Role::Viewer)
}

impl KeyRow {
    fn item(self) -> ApiKeyItem {
        ApiKeyItem {
            prefix: key_prefix(&self.id),
            id: self.id,
            name: self.name,
            role: role(&self.role),
            created_at: from_micros(self.created_at),
            created_by: Actor {
                kind: if self.created_by_kind == "apiKey" {
                    ActorKind::ApiKey
                } else {
                    ActorKind::User
                },
                id: self.created_by_id,
                display_name: self.created_by_name,
            },
            expires_at: from_micros(self.expires_at),
            last_used_at: self.last_used_at.map(from_micros),
            revoked_at: self.revoked_at.map(from_micros),
        }
    }
}

#[derive(QueryableByName)]
struct Found {
    #[diesel(sql_type = Text)]
    tenant_id: String,
}

#[derive(QueryableByName)]
struct Count {
    #[diesel(sql_type = BigInt)]
    n: i64,
}

#[derive(QueryableByName)]
struct Candidate {
    #[diesel(sql_type = Text)]
    user_id: String,
    #[diesel(sql_type = Text)]
    key_role: String,
    #[diesel(sql_type = Bool)]
    secret_ok: bool,
    #[diesel(sql_type = Bool)]
    live: bool,
    #[diesel(sql_type = Text)]
    subject: String,
    #[diesel(sql_type = Text)]
    display_name: String,
    #[diesel(sql_type = Text)]
    owner_role: String,
    #[diesel(sql_type = BigInt)]
    owner_seen_at: i64,
    #[diesel(sql_type = Text)]
    tenant_name: String,
}

/// Keys, kept in Postgres.
#[derive(Clone)]
pub struct PgApiKeyRepository {
    pool: Pool,
}

impl PgApiKeyRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

fn unavailable(_: DbError) -> ApiKeyError {
    ApiKeyError::Unavailable
}

impl ApiKeyRepository for PgApiKeyRepository {
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: KeyRecord,
    ) -> Fut<'a, Result<ApiKeyItem, ApiKeyError>> {
        Box::pin(async move {
            let max = record.max_active;
            let done = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    // One writer per owner at a time, so the limit holds under concurrency.
                    sql_query("SELECT id FROM users WHERE id = $1::uuid FOR UPDATE")
                        .bind::<Text, _>(record.user_id.clone())
                        .execute(conn)
                        .await?;
                    let active: Count = sql_query(
                        "SELECT count(*) AS n FROM api_keys WHERE user_id = $1::uuid \
                           AND revoked_at IS NULL \
                           AND expires_at > TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond'",
                    )
                    .bind::<Text, _>(record.user_id.clone())
                    .bind::<BigInt, _>(micros(record.at))
                    .get_result(conn)
                    .await?;
                    if active.n >= i64::from(max) {
                        return Ok(Err(()));
                    }
                    let (kind, by_id, by_name) = (
                        match record.created_by.kind {
                            ActorKind::ApiKey => "apiKey",
                            ActorKind::User => "user",
                        },
                        record.created_by.id.clone(),
                        record.created_by.display_name.clone(),
                    );
                    let row: KeyRow = sql_query(format!(
                        "WITH k AS (INSERT INTO api_keys (id, tenant_id, user_id, name, role, key_hash, \
                            created_at, created_by_kind, created_by_id, created_by_name, expires_at) \
                         VALUES ($1, current_tenant_id(), $2::uuid, $3, $4, sha256(convert_to($5, 'UTF8')), \
                            TIMESTAMPTZ 'epoch' + $6::bigint * INTERVAL '1 microsecond', $7, $8, $9, \
                            TIMESTAMPTZ 'epoch' + $10::bigint * INTERVAL '1 microsecond') \
                         RETURNING *) SELECT {KEY} FROM k"
                    ))
                    .bind::<Text, _>(record.id.clone())
                    .bind::<Text, _>(record.user_id.clone())
                    .bind::<Text, _>(record.name.clone())
                    .bind::<Text, _>(record.role.as_str())
                    .bind::<Text, _>(record.secret.clone())
                    .bind::<BigInt, _>(micros(record.at))
                    .bind::<Text, _>(kind)
                    .bind::<Text, _>(by_id)
                    .bind::<Text, _>(by_name)
                    .bind::<BigInt, _>(micros(record.expires_at))
                    .get_result(conn)
                    .await?;
                    sql_query("INSERT INTO api_key_index (id, tenant_id) VALUES ($1, current_tenant_id())")
                        .bind::<Text, _>(record.id)
                        .execute(conn)
                        .await?;
                    Ok(Ok(row.item()))
                }
                .boxed()
            })
            .await
            .map_err(unavailable)?;
            done.map_err(|()| {
                ApiKeyError::Invalid(vec![FieldProblem {
                    pointer: "/".to_owned(),
                    message: format!("at most {max} active API keys per user"),
                }])
            })
        })
    }

    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        user_id: &'a str,
        after: Option<(String, String)>,
        limit: u32,
    ) -> Fut<'a, Result<Vec<ApiKeyItem>, ApiKeyError>> {
        Box::pin(async move {
            let user = user_id.to_owned();
            let (after_at, after_id) =
                match after.and_then(|(m, id)| Some((m.parse::<i64>().ok()?, id))) {
                    Some((m, id)) => (Some(m), Some(id)),
                    None => (None, None),
                };
            let rows = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let rows: Vec<KeyRow> = sql_query(format!(
                        "SELECT {KEY} FROM api_keys k WHERE k.user_id = $1::uuid \
                           AND ($2::bigint IS NULL OR (k.created_at, k.id) < \
                                (TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond', $3::text)) \
                         ORDER BY k.created_at DESC, k.id DESC LIMIT $4 + 1"
                    ))
                    .bind::<Text, _>(user)
                    .bind::<Nullable<BigInt>, _>(after_at)
                    .bind::<Nullable<Text>, _>(after_id)
                    .bind::<BigInt, _>(i64::from(limit))
                    .load(conn)
                    .await?;
                    Ok(rows)
                }
                .boxed()
            })
            .await
            .map_err(unavailable)?;
            Ok(rows.into_iter().map(KeyRow::item).collect())
        })
    }

    fn revoke<'a>(
        &'a self,
        tenant: &'a TenantId,
        user_id: &'a str,
        id: &'a str,
        at: SystemTime,
    ) -> Fut<'a, Result<(), ApiKeyError>> {
        Box::pin(async move {
            let (user, key) = (user_id.to_owned(), id.to_owned());
            let changed = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    sql_query(
                        "UPDATE api_keys SET revoked_at = COALESCE(revoked_at, \
                           TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond') \
                         WHERE id = $1 AND user_id = $2::uuid",
                    )
                    .bind::<Text, _>(key)
                    .bind::<Text, _>(user)
                    .bind::<BigInt, _>(micros(at))
                    .execute(conn)
                    .await
                }
                .boxed()
            })
            .await
            .map_err(unavailable)?;
            if changed == 0 {
                return Err(ApiKeyError::NotFound);
            }
            Ok(())
        })
    }

    fn authenticate<'a>(
        &'a self,
        id: &'a str,
        secret: &'a str,
        now: SystemTime,
    ) -> Fut<'a, Result<Option<KeyOwner>, ApiKeyError>> {
        Box::pin(async move {
            let mut conn = self.pool.get().await.map_err(|error| {
                tracing::warn!(%error, "no database connection available");
                ApiKeyError::Unavailable
            })?;
            let found: Option<Found> =
                sql_query("SELECT tenant_id::text AS tenant_id FROM api_key_index WHERE id = $1")
                    .bind::<Text, _>(id)
                    .get_result(&mut conn)
                    .await
                    .map(Some)
                    .or_else(|e| match e {
                        diesel::result::Error::NotFound => Ok(None),
                        other => Err(other),
                    })
                    .map_err(|error| {
                        tracing::error!(%error, "cannot look up the key");
                        ApiKeyError::Unavailable
                    })?;
            drop(conn);
            let Some(found) = found else {
                // Same hashing work as a known id, so timing does not tell them apart.
                self.dummy_hash(secret).await;
                return Ok(None);
            };
            let Ok(tenant) = TenantId::new(&found.tenant_id) else {
                return Ok(None);
            };
            let (key, secret, now_micros) = (id.to_owned(), secret.to_owned(), micros(now));
            let owner = db::with_tenant(&self.pool, &tenant, move |conn| {
                async move {
                    let rows: Vec<Candidate> = sql_query(
                        "SELECT k.user_id::text AS user_id, k.role AS key_role, \
                                (k.key_hash = sha256(convert_to($2, 'UTF8'))) AS secret_ok, \
                                (k.revoked_at IS NULL AND k.expires_at > \
                                   TIMESTAMPTZ 'epoch' + $3::bigint * INTERVAL '1 microsecond') AS live, \
                                u.subject AS subject, u.display_name AS display_name, \
                                u.role AS owner_role, \
                                (extract(epoch from u.role_seen_at) * 1000000)::bigint AS owner_seen_at, \
                                t.name AS tenant_name \
                         FROM api_keys k \
                         JOIN users u ON u.tenant_id = k.tenant_id AND u.id = k.user_id \
                         JOIN tenants t ON t.id = k.tenant_id \
                         WHERE k.id = $1",
                    )
                    .bind::<Text, _>(key.clone())
                    .bind::<Text, _>(secret)
                    .bind::<BigInt, _>(now_micros)
                    .load(conn)
                    .await?;
                    let Some(row) = rows.into_iter().next() else {
                        return Ok(None);
                    };
                    if !(row.secret_ok && row.live) {
                        return Ok(None);
                    }
                    // At most once a minute per key.
                    sql_query(
                        "UPDATE api_keys SET last_used_at = \
                           TIMESTAMPTZ 'epoch' + $2::bigint * INTERVAL '1 microsecond' \
                         WHERE id = $1 AND (last_used_at IS NULL OR last_used_at < \
                           TIMESTAMPTZ 'epoch' + ($2::bigint - 60000000) * INTERVAL '1 microsecond')",
                    )
                    .bind::<Text, _>(key)
                    .bind::<BigInt, _>(now_micros)
                    .execute(conn)
                    .await?;
                    Ok(Some(row))
                }
                .boxed()
            })
            .await
            .map_err(unavailable)?;
            let Some(row) = owner else {
                return Ok(None);
            };
            let Ok(tenant_name) = TenantName::new(&row.tenant_name).or_else(|_| {
                if row.tenant_name == "demo" {
                    Ok(TenantName::dev())
                } else {
                    Err(())
                }
            }) else {
                return Ok(None);
            };
            Ok(Some(KeyOwner {
                tenant_id: tenant,
                tenant: tenant_name,
                user_id: row.user_id,
                subject: row.subject,
                display_name: row.display_name,
                key_id: id.to_owned(),
                key_role: role(&row.key_role),
                owner_role: role(&row.owner_role),
                owner_seen_at: from_micros(row.owner_seen_at),
            }))
        })
    }
}

impl PgApiKeyRepository {
    /// The work a known id costs, for an unknown one.
    async fn dummy_hash(&self, secret: &str) {
        if let Ok(mut conn) = self.pool.get().await {
            let _ = sql_query("SELECT sha256(convert_to($1, 'UTF8')) = sha256('x'::bytea) AS same")
                .bind::<Text, _>(secret)
                .execute(&mut conn)
                .await;
        }
    }
}

/// Keys from the operating system's secure random source (`/dev/urandom`).
#[derive(Debug, Default, Clone, Copy)]
pub struct OsKeyGenerator;

impl KeyGenerator for OsKeyGenerator {
    fn generate(&self) -> Result<(String, String), ApiKeyError> {
        use std::io::Read;
        let mut random = [0u8; 40];
        std::fs::File::open("/dev/urandom")
            .and_then(|mut source| source.read_exact(&mut random))
            .map_err(|error| {
                tracing::error!(%error, "cannot read the operating system's random source");
                ApiKeyError::Unavailable
            })?;
        let id = base32(&random[..8])[..ID_LEN].to_ascii_lowercase();
        let secret = base32(&random[8..]);
        Ok((id, secret))
    }
}
