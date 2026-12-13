//! Tenants in Postgres. The `tenants` table has no `tenant_id` and no
//! row-level security: it is the list of tenants. The application role may
//! only read it and insert into it (migration `tenants_and_roles`).

use std::{future::Future, pin::Pin};

use diesel::{prelude::*, result::DatabaseErrorKind};
use diesel_async::RunQueryDsl;
use tracersaurus_application::tenants::{NewTenant, Tenant, TenantRepository, TenantStoreError};
use tracersaurus_domain::{TenantId, TenantName};

use crate::db::Pool;
use schema::tenants;

pub(crate) mod schema {
    diesel::table! {
        tenants (id) {
            id -> Uuid,
            name -> Text,
            display_name -> Nullable<Text>,
            created_at -> Timestamptz,
        }
    }
}

diesel::define_sql_function! {
    /// `timezone(zone, timestamptz)`: the wall clock time in `zone`.
    fn timezone(zone: diesel::sql_types::Text, at: diesel::sql_types::Timestamptz)
        -> diesel::sql_types::Timestamp;
}

diesel::define_sql_function! {
    /// `to_char(timestamp, format)`.
    fn to_char(at: diesel::sql_types::Timestamp, format: diesel::sql_types::Text)
        -> diesel::sql_types::Text;
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// UTC, RFC 3339, whole seconds.
const RFC3339_UTC: &str = "YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"";

/// The columns as text: ids and times are formatted by Postgres, so no
/// `uuid` or time crate is needed in the service.
type Row = (String, String, Option<String>, String);

/// The tenant list, kept in Postgres.
#[derive(Clone)]
pub struct PgTenantRepository {
    pool: Pool,
}

impl PgTenantRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

/// The columns read, as text. `id::text` is a constant fragment with no input
/// in it. A macro, because the tuple's type is not worth naming.
macro_rules! columns {
    () => {
        (
            diesel::dsl::sql::<diesel::sql_types::Text>("tenants.id::text"),
            tenants::name,
            tenants::display_name,
            to_char(timezone("UTC", tenants::created_at), RFC3339_UTC),
        )
    };
}

fn tenant_from(row: Row) -> Result<Tenant, TenantStoreError> {
    let bad = |what: &str| {
        tracing::error!(
            what,
            "the tenants table holds a value this service cannot read"
        );
        TenantStoreError::Unavailable
    };
    Ok(Tenant {
        id: TenantId::new(&row.0).map_err(|_| bad("id"))?,
        name: TenantName::from_stored(&row.1).map_err(|_| bad("name"))?,
        display_name: row.2,
        created_at: row.3,
    })
}

async fn connection(
    pool: &Pool,
) -> Result<
    bb8::PooledConnection<
        '_,
        diesel_async::pooled_connection::AsyncDieselConnectionManager<
            diesel_async::AsyncPgConnection,
        >,
    >,
    TenantStoreError,
> {
    pool.get().await.map_err(|error| {
        tracing::warn!(%error, "no database connection available");
        TenantStoreError::Unavailable
    })
}

impl TenantRepository for PgTenantRepository {
    fn create<'a>(&'a self, tenant: &'a NewTenant) -> Fut<'a, Result<Tenant, TenantStoreError>> {
        Box::pin(async move {
            let mut conn = connection(&self.pool).await?;
            let row: Row = diesel::insert_into(tenants::table)
                .values((
                    tenants::name.eq(tenant.name.as_str()),
                    tenants::display_name.eq(tenant.display_name.as_ref().map(|d| d.as_str())),
                ))
                .returning(columns!())
                .get_result(&mut conn)
                .await
                .map_err(|error| match error {
                    diesel::result::Error::DatabaseError(DatabaseErrorKind::UniqueViolation, _) => {
                        TenantStoreError::AlreadyExists
                    }
                    other => {
                        tracing::error!(error = %other, "cannot create the tenant");
                        TenantStoreError::Unavailable
                    }
                })?;
            tenant_from(row)
        })
    }

    fn list(&self) -> Fut<'_, Result<Vec<Tenant>, TenantStoreError>> {
        Box::pin(async move {
            let mut conn = connection(&self.pool).await?;
            let rows: Vec<Row> = tenants::table
                .select(columns!())
                .order((tenants::created_at.asc(), tenants::name.asc()))
                .load(&mut conn)
                .await
                .map_err(|error| {
                    tracing::error!(%error, "cannot list the tenants");
                    TenantStoreError::Unavailable
                })?;
            rows.into_iter().map(tenant_from).collect()
        })
    }
}
