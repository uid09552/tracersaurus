//! Looks up whether the project behind a write is archived (REQ-PROJ-011).

use std::{future::Future, pin::Pin};

use diesel::{
    sql_query,
    sql_types::{Bool, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::read_only::{ArchivedProjects, Owner, Unreachable};
use tracersaurus_domain::TenantId;

use crate::db::{Pool, with_tenant};

#[derive(diesel::QueryableByName)]
struct Flag {
    #[diesel(sql_type = Bool)]
    archived: bool,
}

async fn lookup(pool: &Pool, tenant: &TenantId, owner: Owner<'_>) -> Result<bool, Unreachable> {
    let (table, id) = match owner {
        Owner::Project(id) => (None, id),
        Owner::Service(id) => (Some("services"), id),
        Owner::Version(id) => (Some("service_versions"), id),
        Owner::Train(id) => (Some("release_trains"), id),
        Owner::Webhook(id) => (Some("webhooks"), id),
    };
    // Table names come from the list above; the id is bound.
    let query = match table {
        None => "SELECT archived FROM projects WHERE id = as_uuid($1)".to_owned(),
        Some(table) => format!(
            "SELECT p.archived FROM {table} x JOIN projects p ON p.id = x.project_id \
             WHERE x.id = as_uuid($1)"
        ),
    };
    let id = id.to_owned();
    let found: Vec<Flag> = with_tenant(pool, tenant, |conn| {
        Box::pin(async move { sql_query(query).bind::<Text, _>(id).load(conn).await })
    })
    .await
    .map_err(|_| Unreachable)?;
    Ok(found.first().is_some_and(|flag| flag.archived))
}

macro_rules! archived_projects {
    ($($repository:ty),+ $(,)?) => {$(
        impl ArchivedProjects for $repository {
            fn in_archived_project<'a>(
                &'a self,
                tenant: &'a TenantId,
                owner: Owner<'a>,
            ) -> Pin<Box<dyn Future<Output = Result<bool, Unreachable>> + Send + 'a>> {
                Box::pin(lookup(&self.pool, tenant, owner))
            }
        }
    )+};
}

archived_projects!(
    crate::services::PgServiceRepository,
    crate::stages::PgStageRepository,
    crate::stage_rules::PgStageRuleRepository,
    crate::versions::PgVersionRepository,
    crate::stage_events::PgStageEventRepository,
    crate::trains::PgTrainRepository,
    crate::sboms::PgSbomRepository,
    crate::dependencies::PgDependencyRepository,
    crate::webhooks::PgWebhookRepository,
);
