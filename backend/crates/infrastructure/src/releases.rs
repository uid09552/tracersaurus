//! Registering a release in Postgres (REQ-VER-009 to 011). Tenant-scoped with
//! row-level security; every call goes through [`db::with_tenant`].
//!
//! `store` is one transaction. It locks the version row (`FOR UPDATE`) before it
//! reads the history, like `PgStageEventRepository::record`. A refusal comes
//! before the first write, except for a service or version that this transaction
//! creates: those have no history that could refuse anything. A second caller
//! that creates the same service or version hits a unique constraint, which
//! rolls everything back, and is told to try again.

use std::{future::Future, pin::Pin};

use diesel::{
    QueryableByName, sql_query,
    sql_types::{Bool, Text},
};
use diesel_async::RunQueryDsl;
use tracersaurus_application::releases::{
    Place, ReleaseError, ReleaseRecord, ReleaseRepository, Stored, archived, event_key,
};
use tracersaurus_domain::TenantId;

use crate::{
    db::{self, DbError, Pool, TenantWork},
    services, stage_events, versions,
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(QueryableByName)]
struct ProjectRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Bool)]
    archived: bool,
    #[diesel(sql_type = Bool)]
    has_service: bool,
}

#[derive(QueryableByName)]
struct Known {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Bool)]
    archived: bool,
}

#[derive(QueryableByName)]
struct StageRow {
    #[diesel(sql_type = Text)]
    id: String,
    #[diesel(sql_type = Text)]
    name: String,
}

fn error(error: DbError) -> ReleaseError {
    match error {
        DbError::Conflict => ReleaseError::Raced,
        _ => ReleaseError::Unavailable,
    }
}

/// Releases, kept in Postgres.
#[derive(Clone)]
pub struct PgReleaseRepository {
    pool: Pool,
}

impl PgReleaseRepository {
    pub fn new(pool: Pool) -> Self {
        Self { pool }
    }
}

/// The active stages of a project, in order.
async fn active_stages(
    conn: &mut diesel_async::AsyncPgConnection,
    project_id: &str,
) -> Result<Vec<(String, String)>, diesel::result::Error> {
    let rows: Vec<StageRow> = sql_query(
        "SELECT id::text AS id, name FROM stages \
         WHERE project_id = $1::uuid AND NOT archived ORDER BY position, id",
    )
    .bind::<Text, _>(project_id.to_owned())
    .load(conn)
    .await?;
    Ok(rows.into_iter().map(|s| (s.id, s.name)).collect())
}

impl ReleaseRepository for PgReleaseRepository {
    fn place<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
        service: &'a str,
    ) -> Fut<'a, Result<Option<Place>, ReleaseError>> {
        Box::pin(async move {
            let (project, service) = (project.to_owned(), service.to_owned());
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move {
                    let found: Vec<ProjectRow> = sql_query(
                        "SELECT p.id::text AS id, p.archived AS archived, \
                         EXISTS (SELECT 1 FROM services s \
                                 WHERE s.project_id = p.id AND s.name = $2) AS has_service \
                         FROM projects p WHERE p.id = as_uuid($1) OR p.name = $1 \
                         ORDER BY COALESCE(p.id = as_uuid($1), false) DESC LIMIT 1",
                    )
                    .bind::<Text, _>(project)
                    .bind::<Text, _>(service)
                    .load(conn)
                    .await?;
                    let Some(row) = found.into_iter().next() else {
                        return Ok(None);
                    };
                    Ok(Some(Place {
                        stages: active_stages(conn, &row.id).await?,
                        project_id: row.id,
                        archived: row.archived,
                        has_service: row.has_service,
                    }))
                }
                .boxed()
            })
            .await
            .map_err(error)
        })
    }

    fn store<'a>(
        &'a self,
        tenant: &'a TenantId,
        record: ReleaseRecord,
    ) -> Fut<'a, Result<Stored, ReleaseError>> {
        Box::pin(async move {
            db::with_tenant(&self.pool, tenant, move |conn| {
                async move { store(conn, &record).await }.boxed()
            })
            .await
            .map_err(error)?
        })
    }
}

/// An inner error is a refusal; nothing was written before it.
async fn store(
    conn: &mut diesel_async::AsyncPgConnection,
    record: &ReleaseRecord,
) -> Result<Result<Stored, ReleaseError>, diesel::result::Error> {
    let project_id = &record.service.project_id;
    if let Some(stage) = &record.stage {
        let stages = active_stages(conn, project_id).await?;
        if !stages.iter().any(|(id, _)| *id == stage.stage_id) {
            return Ok(Err(ReleaseError::Conflict(
                "the stage was archived at the same time".to_owned(),
            )));
        }
    }
    let known: Vec<Known> = sql_query(
        "SELECT id::text AS id, archived FROM services WHERE project_id = $1::uuid AND name = $2",
    )
    .bind::<Text, _>(project_id.clone())
    .bind::<Text, _>(record.service.name.clone())
    .load(conn)
    .await?;
    let service_created = known.is_empty();
    let service_id = match known.into_iter().next() {
        Some(service) if service.archived => return Ok(Err(archived("service"))),
        Some(service) => service.id,
        None => services::insert(conn, &record.service).await?.id,
    };
    let known = versions::locked(conn, &service_id, &record.version.version).await?;
    let version_created = known.is_none();
    let mut version = match known {
        Some(version) if version.archived => return Ok(Err(ReleaseError::VersionArchived)),
        Some(version) => version,
        None => {
            if let Some(problem) =
                versions::refusal(conn, &service_id, "/version", &record.version.version).await?
            {
                // The service exists, or it has no rule: nothing was written.
                return Ok(Err(ReleaseError::Invalid {
                    problems: vec![problem],
                    allowed: vec![],
                }));
            }
            let mut new = record.version.clone();
            new.service_id = service_id;
            versions::insert(conn, project_id, &new).await?
        }
    };
    let mut row = None;
    if let Some(stage) = &record.stage {
        let mut events = if version_created {
            Vec::new()
        } else {
            stage_events::events_of(conn, &version.id).await?
        };
        let last = events.iter().map(|e| e.recorded_at).max();
        events.retain(|e| e.stage_id == stage.stage_id);
        match stage.decide(project_id, &events, last) {
            Ok(new) => row = new.map(|new| (stage.stage_id.as_str(), new)),
            Err(refused) => return Ok(Err(refused)),
        }
    }
    let change = record.change_to(&version);
    let version_changed = change.is_some();
    if let Some(change) = change {
        let expected = version.updated_at.unwrap_or(version.created_at);
        version = versions::change(conn, &version.id, expected, &change)
            .await?
            .ok_or(diesel::result::Error::NotFound)?;
    }
    let mut event_id = None;
    if let Some((stage_id, row)) = row {
        let event =
            stage_events::insert(conn, &version.id, stage_id, &event_key(&row), &row).await?;
        event_id = Some(event.id);
    }
    Ok(Ok(Stored {
        version,
        service_created,
        version_created,
        version_changed,
        event_id,
    }))
}
