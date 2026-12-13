//! Users and the tenant lookup for authentication.

use std::{future::Future, pin::Pin};

use diesel::{prelude::*, sql_types::Text};
use diesel_async::RunQueryDsl;
use tracersaurus_application::auth::{AuthError, Principal, UserDirectory};
use tracersaurus_domain::{TenantId, TenantName};

use crate::{
    db::{self, Pool, TenantWork},
    tenants::schema::tenants,
};

diesel::table! {
    users (id) {
        id -> Uuid,
        tenant_id -> Uuid,
        issuer -> Text,
        subject -> Text,
        display_name -> Text,
        role -> Text,
        role_seen_at -> Timestamptz,
    }
}

diesel::define_sql_function! {
    /// The tenant of the current transaction (see the migration).
    fn current_tenant_id() -> diesel::sql_types::Uuid;
}

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Users and tenants in Postgres.
#[derive(Clone)]
pub struct PgUserDirectory {
    pool: Pool,
}

impl PgUserDirectory {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

impl UserDirectory for PgUserDirectory {
    fn tenant_id<'a>(
        &'a self,
        name: &'a TenantName,
    ) -> Fut<'a, Result<Option<TenantId>, AuthError>> {
        Box::pin(async move {
            let mut conn = self.pool.get().await.map_err(|error| {
                tracing::warn!(%error, "no database connection available");
                AuthError::Unavailable
            })?;
            let id: Option<String> = tenants::table
                .filter(tenants::name.eq(name.as_str()))
                .select(diesel::dsl::sql::<Text>("tenants.id::text"))
                .first(&mut conn)
                .await
                .optional()
                .map_err(|error| {
                    tracing::error!(%error, "cannot look up the tenant");
                    AuthError::Unavailable
                })?;
            id.map(|id| TenantId::new(&id))
                .transpose()
                .map_err(|_| AuthError::Unavailable)
        })
    }

    fn record_login<'a>(
        &'a self,
        tenant: &'a TenantId,
        principal: &'a Principal,
    ) -> Fut<'a, Result<String, AuthError>> {
        Box::pin(async move {
            // Owned, so the work can live as long as the connection it borrows.
            let (issuer, subject) = (principal.issuer.clone(), principal.subject.clone());
            let (name, role) = (principal.display_name.clone(), principal.role);
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    diesel::insert_into(users::table)
                        .values((
                            users::tenant_id.eq(current_tenant_id()),
                            users::issuer.eq(issuer.as_str()),
                            users::subject.eq(subject.as_str()),
                            users::display_name.eq(name.as_str()),
                            users::role.eq(role.as_str()),
                        ))
                        .on_conflict((users::tenant_id, users::issuer, users::subject))
                        .do_update()
                        .set((
                            users::display_name.eq(name.as_str()),
                            users::role.eq(role.as_str()),
                            users::role_seen_at.eq(diesel::dsl::now),
                        ))
                        .returning(diesel::dsl::sql::<Text>("users.id::text"))
                        .get_result::<String>(conn)
                        .await
                }
                .boxed()
            })
            .await
            .map_err(|_| AuthError::Unavailable)
        })
    }
}
