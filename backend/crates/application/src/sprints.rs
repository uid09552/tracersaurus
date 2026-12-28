//! Project sprint schedule use cases (REQ-SPR-001 to REQ-SPR-004).

use std::{future::Future, pin::Pin, sync::Arc};

use tracersaurus_domain::{SprintSchedule, TenantId, utc_date};

use crate::{
    auth::AuthContext,
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::{Actor, is_id, well_formed},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SprintState {
    pub archived: bool,
    pub schedule: Option<SprintSchedule>,
    pub revision: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SprintView {
    pub schedule: Option<SprintSchedule>,
    pub etag: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SprintChange {
    Create {
        start_date: String,
        start_number: u32,
        cycle_weeks: u32,
        months: u32,
    },
    Extend {
        end_exclusive: String,
    },
    Adjust {
        start_date: String,
        cycle_weeks: u32,
        months: u32,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SprintError {
    NotFound,
    Conflict,
    /// The project is archived and takes no writes (409).
    ProjectArchived,
    PreconditionRequired,
    BadIfMatch,
    PreconditionFailed,
    Invalid(tracersaurus_domain::SprintError),
    Unavailable,
}

pub trait SprintRepository: Send + Sync {
    fn load<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
    ) -> Fut<'a, Result<Option<SprintState>, SprintError>>;

    fn replace<'a>(
        &'a self,
        tenant: &'a TenantId,
        project: &'a str,
        expected_revision: Option<i64>,
        schedule: SprintSchedule,
        actor: Actor,
    ) -> Fut<'a, Result<SprintState, SprintError>>;
}

pub struct Sprints {
    repository: Arc<dyn SprintRepository>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

fn etag(tenant: &TenantId, project: &str, revision: Option<i64>) -> String {
    let revision = revision.map_or_else(|| "empty".to_owned(), |value| value.to_string());
    format!("\"{}-{project}-{revision}\"", tenant.as_str())
}

impl Sprints {
    pub fn new(
        repository: Arc<dyn SprintRepository>,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
            repository,
            clock,
            audit,
        }
    }

    async fn state(
        &self,
        context: &AuthContext,
        project: &str,
    ) -> Result<SprintState, SprintError> {
        if !is_id(project) {
            return Err(SprintError::NotFound);
        }
        self.repository
            .load(&context.tenant_id, project)
            .await?
            .ok_or(SprintError::NotFound)
    }

    pub async fn get(
        &self,
        context: &AuthContext,
        project: &str,
    ) -> Result<SprintView, SprintError> {
        let state = self.state(context, project).await?;
        Ok(SprintView {
            etag: etag(&context.tenant_id, project, state.revision),
            schedule: state.schedule,
        })
    }

    pub async fn change(
        &self,
        context: &AuthContext,
        project: &str,
        if_match: Option<&str>,
        change: SprintChange,
    ) -> Result<SprintView, SprintError> {
        let state = self.check(context, project, if_match).await?;
        let schedule = match (state.schedule, change) {
            (
                None,
                SprintChange::Create {
                    start_date,
                    start_number,
                    cycle_weeks,
                    months,
                },
            ) => SprintSchedule::create(&start_date, start_number, cycle_weeks, months)
                .map_err(SprintError::Invalid)?,
            (Some(mut schedule), SprintChange::Extend { end_exclusive }) => {
                schedule
                    .extend(&end_exclusive)
                    .map_err(SprintError::Invalid)?;
                schedule
            }
            (
                Some(mut schedule),
                SprintChange::Adjust {
                    start_date,
                    cycle_weeks,
                    months,
                },
            ) => {
                schedule
                    .adjust(
                        &start_date,
                        cycle_weeks,
                        months,
                        &utc_date(self.clock.now()),
                    )
                    .map_err(SprintError::Invalid)?;
                schedule
            }
            _ => return Err(SprintError::Conflict),
        };
        let stored = self
            .repository
            .replace(
                &context.tenant_id,
                project,
                state.revision,
                schedule,
                Actor::of(context),
            )
            .await?;
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            resource: Some("sprintSchedule".to_owned()),
            resource_id: Some(project.to_owned()),
        });
        Ok(SprintView {
            etag: etag(&context.tenant_id, project, stored.revision),
            schedule: stored.schedule,
        })
    }

    pub async fn check(
        &self,
        context: &AuthContext,
        project: &str,
        if_match: Option<&str>,
    ) -> Result<SprintState, SprintError> {
        let state = self.state(context, project).await?;
        let expected = if_match.ok_or(SprintError::PreconditionRequired)?;
        if !well_formed(expected) {
            return Err(SprintError::BadIfMatch);
        }
        if expected != etag(&context.tenant_id, project, state.revision) {
            return Err(SprintError::PreconditionFailed);
        }
        if state.archived {
            return Err(SprintError::ProjectArchived);
        }
        Ok(state)
    }
}
