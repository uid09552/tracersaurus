//! PostgreSQL access: a bounded connection pool, embedded migrations run by
//! `tracersaurus migrate`, and the readiness probe.
//!
//! Queries use the Diesel DSL. Raw SQL is allowed only for setting the tenant
//! and for recursive graph queries (`docs/guardrails/architecture.md`); nothing
//! in this module needs it.

use std::{future::Future, pin::Pin, time::Duration};

use tracersaurus_application::acting;
use tracersaurus_domain::TenantId;

use bb8::Pool as Bb8Pool;
use diesel::{QueryDsl, migration::MigrationSource, pg::Pg};
use diesel_async::{
    AsyncConnection, AsyncPgConnection, RunQueryDsl,
    async_connection_wrapper::AsyncConnectionWrapper,
    pooled_connection::AsyncDieselConnectionManager,
};
use diesel_migrations::{EmbeddedMigrations, MigrationHarness, embed_migrations};
use tracersaurus_application::ports::Readiness;

/// Migrations committed in `backend/migrations/`, compiled into the binary.
const MIGRATIONS: EmbeddedMigrations = embed_migrations!("../../migrations");

/// Key of the advisory lock that serializes `migrate` runs (ASCII "tracersa").
const MIGRATION_LOCK_KEY: i64 = 0x7472_6163_6572_7361;

/// How long the readiness query may take once a connection is in hand.
const READINESS_QUERY_TIMEOUT: Duration = Duration::from_secs(2);

diesel::define_sql_function! {
    fn pg_advisory_lock(key: diesel::sql_types::BigInt);
}

diesel::define_sql_function! {
    fn pg_advisory_unlock(key: diesel::sql_types::BigInt) -> diesel::sql_types::Bool;
}

/// Diesel's own bookkeeping table, read to see which migrations are applied.
mod applied {
    diesel::table! {
        __diesel_schema_migrations (version) {
            version -> VarChar,
        }
    }
}

diesel::define_sql_function! {
    /// `set_config(name, value, is_local)`. Used only by [`with_tenant`].
    fn set_config(
        name: diesel::sql_types::Text,
        value: diesel::sql_types::Text,
        is_local: diesel::sql_types::Bool
    ) -> diesel::sql_types::Text;
}

/// A pool of PostgreSQL connections.
pub type Pool = Bb8Pool<AsyncDieselConnectionManager<AsyncPgConnection>>;

/// What the pool needs, taken from the validated configuration.
#[derive(Clone)]
pub struct DbSettings {
    /// `postgres://` URL. Contains the password, so it is never logged.
    pub url: String,
    /// Maximum number of connections.
    pub pool_size: u32,
    /// How long to wait to open or acquire a connection.
    pub connect_timeout: Duration,
}

impl std::fmt::Debug for DbSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DbSettings")
            .field("url", &"[redacted]")
            .field("pool_size", &self.pool_size)
            .field("connect_timeout", &self.connect_timeout)
            .finish()
    }
}

/// Database failures. The messages never contain the connection URL or password.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("cannot connect to the database: {0}")]
    Connect(String),
    #[error("migration failed: {0}")]
    Migration(String),
    #[error("invalid database settings: {0}")]
    Settings(&'static str),
    /// No connection could be had from the pool in time.
    #[error("no database connection available")]
    Unavailable,
    /// A unique constraint was violated: the row exists already.
    #[error("the row exists already")]
    Conflict,
    /// A query failed. The cause is logged, never returned: it may name
    /// tables, columns or values.
    #[error("database operation failed")]
    Query,
}

/// Removes the password of `url` from `message`.
fn redact(message: String, url: &str) -> String {
    let password = url
        .split_once("://")
        .and_then(|(_, rest)| rest.split_once('@'))
        .and_then(|(userinfo, _)| userinfo.split_once(':'))
        .map(|(_, password)| password);
    match password {
        Some(password) if !password.is_empty() => message.replace(password, "[redacted]"),
        _ => message,
    }
}

/// Builds the pool without connecting, so the service starts and `/readyz`
/// reports the database as down until it is reachable.
pub fn pool(settings: &DbSettings) -> Result<Pool, DbError> {
    if settings.pool_size == 0 {
        return Err(DbError::Settings("pool size must be at least 1"));
    }
    let manager = AsyncDieselConnectionManager::<AsyncPgConnection>::new(&settings.url);
    Ok(Pool::builder()
        .max_size(settings.pool_size)
        .connection_timeout(settings.connect_timeout)
        .build_unchecked(manager))
}

/// How busy the pool is, for metrics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolState {
    /// Connections open now, idle or not.
    pub connections: u32,
    pub idle: u32,
    /// Connections handed out right now.
    pub in_use: u32,
    /// The configured maximum.
    pub max: u32,
}

impl PoolState {
    /// Share of the pool in use, from 0.0 to 1.0. At 1.0 new requests wait.
    pub fn saturation(&self) -> f64 {
        if self.max == 0 {
            0.0
        } else {
            f64::from(self.in_use) / f64::from(self.max)
        }
    }
}

/// A snapshot of `pool`, whose configured size is `max`.
pub fn pool_state(pool: &Pool, max: u32) -> PoolState {
    let state = pool.state();
    PoolState {
        connections: state.connections,
        idle: state.idle_connections,
        in_use: state.connections.saturating_sub(state.idle_connections),
        max,
    }
}

/// Versions of the migrations compiled into this binary, oldest first.
pub fn embedded_versions() -> Vec<String> {
    MigrationSource::<Pg>::migrations(&MIGRATIONS)
        .map(|migrations| {
            let mut versions: Vec<String> = migrations
                .iter()
                .map(|migration| migration.name().version().to_string())
                .collect();
            versions.sort();
            versions
        })
        .unwrap_or_default()
}

/// Applies pending migrations and returns the versions applied (empty when the
/// database is up to date). An advisory lock serializes concurrent runs, so
/// two migration Jobs never race.
pub async fn migrate(url: &str) -> Result<Vec<String>, DbError> {
    let connection = AsyncPgConnection::establish(url)
        .await
        .map_err(|error| DbError::Connect(redact(error.to_string(), url)))?;
    let mut connection = AsyncConnectionWrapper::<AsyncPgConnection>::from(connection);
    let url = url.to_owned();

    tokio::task::spawn_blocking(move || {
        let fail =
            |error: &dyn std::fmt::Display| DbError::Migration(redact(error.to_string(), &url));
        diesel::RunQueryDsl::execute(
            diesel::select(pg_advisory_lock(MIGRATION_LOCK_KEY)),
            &mut connection,
        )
        .map_err(|error| fail(&error))?;
        let applied = connection
            .run_pending_migrations(MIGRATIONS)
            .map_err(|error| fail(&*error))
            .map(|versions| versions.iter().map(ToString::to_string).collect());
        // Closing the connection also releases the lock; unlocking explicitly
        // keeps the intent visible and the result of a failed run unchanged.
        let _ = diesel::RunQueryDsl::execute(
            diesel::select(pg_advisory_unlock(MIGRATION_LOCK_KEY)),
            &mut connection,
        );
        applied
    })
    .await
    .map_err(|error| DbError::Migration(error.to_string()))?
}

/// Writes how long the change history is kept (ADR 0027), or with `None` that
/// it is kept for ever. Only the owner of the tables can do this.
pub async fn set_change_log_retention(url: &str, keep_days: Option<u32>) -> Result<(), DbError> {
    let mut connection = AsyncPgConnection::establish(url)
        .await
        .map_err(|error| DbError::Connect(redact(error.to_string(), url)))?;
    let keep = keep_days.map(|days| i32::try_from(days).unwrap_or(i32::MAX));
    // One statement: the period is replaced or removed as a whole.
    let statement = match keep {
        Some(_) => {
            "INSERT INTO retention_settings (keep_days) VALUES ($1) \
             ON CONFLICT (id) DO UPDATE SET keep_days = EXCLUDED.keep_days"
        }
        None => "DELETE FROM retention_settings WHERE $1::integer IS NULL",
    };
    let query = diesel::sql_query(statement)
        .bind::<diesel::sql_types::Nullable<diesel::sql_types::Integer>, _>(keep);
    diesel_async::RunQueryDsl::execute(query, &mut connection)
        .await
        .map_err(|error| DbError::Migration(redact(error.to_string(), url)))?;
    Ok(())
}

/// Readiness: the database is reachable and every embedded migration is applied.
pub struct DatabaseReadiness {
    pool: Option<Pool>,
}

impl DatabaseReadiness {
    pub fn new(pool: Pool) -> Self {
        Self { pool: Some(pool) }
    }

    /// No database is configured, so the service can never be ready.
    pub fn unconfigured() -> Self {
        Self { pool: None }
    }
}

async fn migrations_applied(pool: &Pool) -> bool {
    let Ok(mut connection) = pool.get().await else {
        return false;
    };
    use applied::__diesel_schema_migrations::{table, version};
    let query = table.select(version).load::<String>(&mut connection);
    let Ok(Ok(versions)) = tokio::time::timeout(READINESS_QUERY_TIMEOUT, query).await else {
        return false;
    };
    embedded_versions()
        .iter()
        .all(|expected| versions.contains(expected))
}

impl Readiness for DatabaseReadiness {
    fn is_ready(&self) -> Pin<Box<dyn Future<Output = bool> + Send + '_>> {
        Box::pin(async move {
            match &self.pool {
                Some(pool) => migrations_applied(pool).await,
                None => false,
            }
        })
    }
}

/// The work to run in a tenant transaction, as a boxed future that borrows the connection.
pub type TenantFuture<'c, T> =
    Pin<Box<dyn Future<Output = Result<T, diesel::result::Error>> + Send + 'c>>;

/// `.boxed()` for the future a [`with_tenant`] closure returns.
pub trait TenantWork<'c, T>:
    Future<Output = Result<T, diesel::result::Error>> + Send + 'c + Sized
{
    fn boxed(self) -> TenantFuture<'c, T> {
        Box::pin(self)
    }
}

impl<'c, T, F> TenantWork<'c, T> for F where
    F: Future<Output = Result<T, diesel::result::Error>> + Send + 'c
{
}

/// Runs `work` in one transaction with the tenant set (ADR 0002). This is the
/// only way to get a connection for tenant data: the tenant is set with a bind
/// parameter and is local to the transaction, so a pooled connection never
/// keeps it. Without a tenant every policy matches no row. A failed query
/// rolls everything back and is reported as [`DbError::Query`], with the cause
/// only in the log.
pub async fn with_tenant<T, F>(pool: &Pool, tenant: &TenantId, work: F) -> Result<T, DbError>
where
    T: Send,
    F: for<'c> FnOnce(&'c mut AsyncPgConnection) -> TenantFuture<'c, T> + Send,
{
    let mut connection = pool.get().await.map_err(|error| {
        tracing::warn!(%error, "no database connection available");
        DbError::Unavailable
    })?;
    let tenant = tenant.as_str().to_owned();
    // Recorded with every change (ADR 0023). Read here, while the request is polled.
    let actor = acting::current();
    connection
        .transaction(async |connection| {
            // One statement for all settings, to save round trips (#269).
            let tenant = set_config("app.tenant_id", tenant.as_str(), true);
            match &actor {
                Some(actor) => {
                    diesel::select((
                        tenant,
                        set_config("app.actor_kind", actor.kind.as_str(), true),
                        set_config("app.actor_id", actor.id.as_str(), true),
                        set_config("app.actor_name", actor.display_name.as_str(), true),
                    ))
                    .execute(connection)
                    .await?
                }
                None => diesel::select(tenant).execute(connection).await?,
            };
            work(connection).await
        })
        .await
        .map_err(|error: diesel::result::Error| match error {
            diesel::result::Error::DatabaseError(
                diesel::result::DatabaseErrorKind::UniqueViolation,
                _,
            ) => DbError::Conflict,
            other => {
                tracing::error!(error = %other, "tenant transaction failed");
                DbError::Query
            }
        })
}

/// Tables that have no `tenant_id` by design.
const GLOBAL_TABLES: [&str; 4] = [
    "tenants",
    "api_key_index",
    "retention_settings",
    "__diesel_schema_migrations",
];

#[derive(diesel::QueryableByName)]
struct TableRow {
    #[diesel(sql_type = diesel::sql_types::Text)]
    name: String,
    #[diesel(sql_type = diesel::sql_types::Bool)]
    has_tenant_id: bool,
    #[diesel(sql_type = diesel::sql_types::Bool)]
    rls: bool,
    #[diesel(sql_type = diesel::sql_types::Bool)]
    forced: bool,
    #[diesel(sql_type = diesel::sql_types::Bool)]
    has_policy: bool,
}

#[derive(diesel::QueryableByName)]
struct ForeignKeyRow {
    #[diesel(sql_type = diesel::sql_types::Text)]
    table_name: String,
    #[diesel(sql_type = diesel::sql_types::Text)]
    constraint_name: String,
}

/// Checks the schema against the tenant isolation rules and returns every
/// violation (empty when the schema is fine). Every table outside the
/// allow-list must have `tenant_id uuid NOT NULL`, row-level security enabled
/// and forced, an `ALL` policy on `current_tenant_id()`, and its foreign keys
/// must include `tenant_id`. These are catalog queries (the one place besides
/// the tenant setting that needs raw SQL); run it against a migrated database.
pub async fn lint_schema(url: &str) -> Result<Vec<String>, DbError> {
    let mut connection = AsyncPgConnection::establish(url)
        .await
        .map_err(|error| DbError::Connect(redact(error.to_string(), url)))?;
    let global = GLOBAL_TABLES.map(|name| format!("'{name}'")).join(", ");

    let tables: Vec<TableRow> = diesel::sql_query(format!(
        "SELECT c.relname::text AS name, \
                EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = c.oid AND a.attnum > 0 \
                        AND NOT a.attisdropped AND a.attname = 'tenant_id' \
                        AND a.atttypid = 'uuid'::regtype AND a.attnotnull) AS has_tenant_id, \
                c.relrowsecurity AS rls, \
                c.relforcerowsecurity AS forced, \
                EXISTS (SELECT 1 FROM pg_policy p WHERE p.polrelid = c.oid AND p.polcmd = '*' \
                        AND pg_get_expr(p.polqual, p.polrelid) LIKE '%current_tenant_id()%' \
                        AND pg_get_expr(p.polwithcheck, p.polrelid) LIKE '%current_tenant_id()%') AS has_policy \
         FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' AND c.relkind IN ('r', 'p') AND c.relname NOT IN ({global}) \
         ORDER BY c.relname"
    ))
    .load(&mut connection)
    .await
    .map_err(|_| DbError::Query)?;

    let foreign_keys: Vec<ForeignKeyRow> = diesel::sql_query(format!(
        "SELECT cl.relname::text AS table_name, con.conname::text AS constraint_name \
         FROM pg_constraint con \
         JOIN pg_class cl ON cl.oid = con.conrelid \
         JOIN pg_namespace n ON n.oid = cl.relnamespace \
         WHERE con.contype = 'f' AND n.nspname = 'public' AND cl.relname NOT IN ({global}) \
           AND NOT EXISTS (SELECT 1 FROM pg_attribute a WHERE a.attrelid = con.conrelid \
                           AND a.attname = 'tenant_id' AND a.attnum = ANY (con.conkey)) \
         ORDER BY cl.relname, con.conname"
    ))
    .load(&mut connection)
    .await
    .map_err(|_| DbError::Query)?;

    let mut violations = Vec::new();
    for table in tables {
        let name = &table.name;
        if !table.has_tenant_id {
            violations.push(format!("table {name}: no tenant_id uuid NOT NULL column"));
        }
        if !table.rls {
            violations.push(format!("table {name}: row-level security is not enabled"));
        }
        if !table.forced {
            violations.push(format!("table {name}: FORCE ROW LEVEL SECURITY is not set"));
        }
        if !table.has_policy {
            violations.push(format!(
                "table {name}: no ALL policy that checks tenant_id = current_tenant_id() (USING and WITH CHECK)"
            ));
        }
    }
    for key in foreign_keys {
        violations.push(format!(
            "table {}: foreign key {} does not include tenant_id",
            key.table_name, key.constraint_name
        ));
    }
    Ok(violations)
}
