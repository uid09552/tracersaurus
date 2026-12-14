//! Packages in Postgres (task T6.1). Tenant-scoped with row-level security
//! (migration `packages`); every call goes through [`db::with_tenant`].
//!
//! `find_or_create` is one `INSERT .. ON CONFLICT (tenant_id, key_hash) DO
//! UPDATE` that returns the id, so concurrent registrations of one key end in
//! one row and the same id, with no read-then-write race.

use std::{future::Future, pin::Pin};

use diesel::{
    QueryableByName,
    sql_types::{Bool, Nullable, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::packages::{PackageError, PackageRecord, PackageRepository};
use tracersaurus_domain::{PackageIdentity, TenantId};

use crate::db::{self, DbError, Pool, TenantWork};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(QueryableByName)]
struct Stored {
    #[diesel(sql_type = Text)]
    id: String,
}

/// Packages, kept in Postgres.
#[derive(Clone)]
pub struct PgPackageRepository {
    pool: Pool,
}

impl PgPackageRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

fn error(_: DbError) -> PackageError {
    PackageError::Unavailable
}

impl PackageRepository for PgPackageRepository {
    fn find_or_create<'a>(
        &'a self,
        tenant: &'a TenantId,
        identity: &'a PackageIdentity,
    ) -> Fut<'a, Result<PackageRecord, PackageError>> {
        Box::pin(async move {
            let wanted = identity.clone();
            let id = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let rows: Vec<Stored> = diesel::sql_query(
                        "INSERT INTO packages \
                         (tenant_id, key, purl, purl_missing, type, namespace, name, version) \
                         VALUES (current_tenant_id(), $1, $2, $3, $4, $5, $6, $7) \
                         ON CONFLICT (tenant_id, key_hash) DO UPDATE SET key = packages.key \
                         RETURNING id::text AS id",
                    )
                    .bind::<Text, _>(&wanted.key)
                    .bind::<Nullable<Text>, _>(&wanted.purl)
                    .bind::<Bool, _>(wanted.purl_missing)
                    .bind::<Text, _>(&wanted.kind)
                    .bind::<Nullable<Text>, _>(&wanted.namespace)
                    .bind::<Text, _>(&wanted.name)
                    .bind::<Text, _>(&wanted.version)
                    .load(conn)
                    .await?;
                    Ok(rows)
                }
                .boxed()
            })
            .await
            .map_err(error)?
            .into_iter()
            .next()
            .ok_or(PackageError::Unavailable)?
            .id;
            Ok(PackageRecord {
                id,
                identity: identity.clone(),
            })
        })
    }
}
