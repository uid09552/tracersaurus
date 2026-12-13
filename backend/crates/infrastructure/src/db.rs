//! PostgreSQL access: a bounded connection pool, embedded migrations run by
//! `tracersaurus migrate`, and the readiness probe.
//!
//! Queries use the Diesel DSL. Raw SQL is allowed only for setting the tenant
//! and for recursive graph queries (`docs/guardrails/architecture.md`); nothing
//! in this module needs it.

use std::{future::Future, pin::Pin, time::Duration};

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
