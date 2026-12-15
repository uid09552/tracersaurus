//! Usage counts for the per-tenant quotas (task T1.15). Every count runs in a
//! tenant transaction, so row-level security limits it to the caller's tenant.

use std::{future::Future, pin::Pin};

use diesel::{dsl::sql, prelude::*, sql_types::BigInt};
use diesel_async::RunQueryDsl;
use diesel_async::futures_util::FutureExt;
use tracersaurus_application::quotas::{QuotaError, QuotaUsage, Resource};
use tracersaurus_domain::TenantId;

use crate::db::{self, Pool};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

diesel::table! {
    projects (id) {
        id -> Uuid,
    }
}

diesel::table! {
    services (id) {
        id -> Uuid,
    }
}

diesel::table! {
    sboms (id) {
        id -> Uuid,
    }
}

diesel::table! {
    sbom_files (tenant_id, sha256) {
        tenant_id -> Uuid,
        sha256 -> Bytea,
    }
}

/// Counts rows in Postgres.
#[derive(Clone)]
pub struct PgQuotaUsage {
    pool: Pool,
}

impl PgQuotaUsage {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

impl QuotaUsage for PgQuotaUsage {
    fn used<'a>(
        &'a self,
        tenant: &'a TenantId,
        resource: Resource,
    ) -> Fut<'a, Result<u64, QuotaError>> {
        Box::pin(async move {
            let count: i64 = db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    match resource {
                        Resource::Projects => projects::table.count().get_result(conn).await,
                        Resource::Services => services::table.count().get_result(conn).await,
                        Resource::Sboms => sboms::table.count().get_result(conn).await,
                        Resource::SbomBytes => {
                            sbom_files::table
                                .select(sql::<BigInt>(
                                    "coalesce(sum(octet_length(content)), 0)::bigint",
                                ))
                                .get_result(conn)
                                .await
                        }
                    }
                }
                .boxed()
            })
            .await
            .map_err(|_| QuotaError::Unavailable)?;
            Ok(u64::try_from(count).unwrap_or(0))
        })
    }
}
