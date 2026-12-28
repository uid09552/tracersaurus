//! Stages of a project (task T3.1, REQ-STAGE-001 to 007): list, add, rename,
//! archive, move the release-of-record flag, and reorder.
//!
//! The use case checks what it can without the data (names, shapes, an empty
//! change); the repository checks the rest while it holds the project locked,
//! so two callers cannot both move the flag or both add the 20th stage.

use std::{future::Future, pin::Pin, sync::Arc, time::SystemTime};

use tracersaurus_domain::{FieldProblem, TenantId, check_name, truncate_to_micros};

use crate::read_only::{ARCHIVED_PROJECT, ArchivedProjects, Owner};
use crate::{
    auth::AuthContext,
    ports::{AuditAction, AuditEvent, AuditLog, Clock},
    projects::Actor,
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The most active stages a project can have.
pub const MAX_STAGES: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageItem {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub position: i32,
    pub release_of_record: bool,
    pub archived: bool,
    pub created_at: SystemTime,
    pub created_by: Actor,
    pub updated_at: Option<SystemTime>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageError {
    /// A rule is broken (422).
    Invalid(Vec<FieldProblem>),
    /// The project or stage is unknown, or in another tenant (404).
    NotFound,
    /// The request clashes with the current state; says how (409).
    Conflict(&'static str),
    /// The store could not be reached (503).
    Unavailable,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StageChange {
    pub name: Option<String>,
    pub archived: Option<bool>,
    /// Only `true` is allowed: it moves the flag to this stage.
    pub release_of_record: Option<bool>,
}

pub trait StageRepository: ArchivedProjects {
    /// The stages in order. `NotFound` if the project is unknown.
    fn list<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        include_archived: bool,
    ) -> Fut<'a, Result<Vec<StageItem>, StageError>>;

    /// Adds a stage at the end. `Invalid` at the 21st active stage, `Conflict` for a taken name.
    fn create<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        name: &'a str,
        actor: Actor,
        at: SystemTime,
    ) -> Fut<'a, Result<StageItem, StageError>>;

    /// Applies `change` in one step. `Conflict` if it would archive or leave
    /// the flagged stage unflagged, flag an archived stage, or take a used name.
    fn update<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        stage_id: &'a str,
        change: StageChange,
        at: SystemTime,
    ) -> Fut<'a, Result<StageItem, StageError>>;

    /// Sets the order of all active stages. `Invalid` unless `ids` names each exactly once.
    fn reorder<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        ids: Vec<String>,
        at: SystemTime,
    ) -> Fut<'a, Result<Vec<StageItem>, StageError>>;
}

const NAME_TAKEN: &str = "a stage with this name already exists";

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

/// The stages of one project in order (position, then ID), archived ones only on request.
pub fn in_order(items: &[StageItem], include_archived: bool) -> Vec<StageItem> {
    let mut out: Vec<StageItem> = items
        .iter()
        .filter(|s| include_archived || !s.archived)
        .cloned()
        .collect();
    out.sort_by(|a, b| (a.position, &a.id).cmp(&(b.position, &b.id)));
    out
}

/// The rules for adding a stage, on the project's current stages: its position,
/// or why not. Repositories call this while they hold the project locked.
pub fn check_create(items: &[StageItem], name: &str) -> Result<i32, StageError> {
    if items.iter().filter(|s| !s.archived).count() >= MAX_STAGES {
        return Err(StageError::Invalid(vec![problem(
            "",
            "a project has at most 20 stages",
        )]));
    }
    if items
        .iter()
        .any(|s| !s.archived && same_name(&s.name, name))
    {
        return Err(StageError::Conflict(NAME_TAKEN));
    }
    Ok(items.iter().map(|s| s.position + 1).max().unwrap_or(0))
}

/// The rules for changing a stage: the stage as it will be, or why not. Moving
/// the flag (`release_of_record`) is for the caller to apply to the others.
pub fn check_update(
    items: &[StageItem],
    stage_id: &str,
    change: &StageChange,
) -> Result<StageItem, StageError> {
    let current = items
        .iter()
        .find(|s| s.id == stage_id)
        .ok_or(StageError::NotFound)?;
    let archived = change.archived.unwrap_or(current.archived);
    let flag = change.release_of_record == Some(true);
    if flag && archived {
        return Err(StageError::Conflict(
            "an archived stage cannot be the release-of-record stage",
        ));
    }
    if archived && !current.archived && current.release_of_record {
        return Err(StageError::Conflict(
            "move the release-of-record flag to another stage first",
        ));
    }
    let name = change.name.clone().unwrap_or_else(|| current.name.clone());
    if !archived
        && items
            .iter()
            .any(|s| s.id != stage_id && !s.archived && same_name(&s.name, &name))
    {
        return Err(StageError::Conflict(NAME_TAKEN));
    }
    Ok(StageItem {
        name,
        archived,
        release_of_record: flag || (current.release_of_record && !archived),
        ..current.clone()
    })
}

/// `ids` must name every active stage exactly once.
pub fn check_reorder(items: &[StageItem], ids: &[String]) -> Result<(), StageError> {
    let mut active: Vec<&String> = items
        .iter()
        .filter(|s| !s.archived)
        .map(|s| &s.id)
        .collect();
    let mut given: Vec<&String> = ids.iter().collect();
    active.sort();
    given.sort();
    if active == given {
        Ok(())
    } else {
        Err(StageError::Invalid(vec![problem(
            "/stageIds",
            "name every active stage of the project exactly once",
        )]))
    }
}

pub struct Stages {
    repository: Arc<dyn StageRepository>,
    clock: Arc<dyn Clock>,
    audit: Arc<dyn AuditLog>,
}

fn is_id(text: &str) -> bool {
    TenantId::new(text).is_ok()
}

fn problem(pointer: &str, message: &str) -> FieldProblem {
    FieldProblem {
        pointer: pointer.to_owned(),
        message: message.to_owned(),
    }
}

impl Stages {
    pub fn new(
        repository: Arc<dyn StageRepository>,
        clock: Arc<dyn Clock>,
        audit: Arc<dyn AuditLog>,
    ) -> Self {
        Self {
            repository,
            clock,
            audit,
        }
    }

    fn audited(&self, context: &AuthContext, stage_id: &str) {
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            resource: Some("stage".to_owned()),
            resource_id: Some(stage_id.to_owned()),
        });
    }

    fn now(&self) -> SystemTime {
        truncate_to_micros(self.clock.now())
    }

    pub async fn list(
        &self,
        context: &AuthContext,
        project_id: &str,
        include_archived: bool,
    ) -> Result<Vec<StageItem>, StageError> {
        if !is_id(project_id) {
            return Err(StageError::NotFound);
        }
        self.repository
            .list(&context.tenant_id, project_id, include_archived)
            .await
    }

    pub async fn create(
        &self,
        context: &AuthContext,
        project_id: &str,
        name: &str,
    ) -> Result<StageItem, StageError> {
        if !is_id(project_id) {
            return Err(StageError::NotFound);
        }
        if let Some(found) = check_name("/name", name) {
            return Err(StageError::Invalid(vec![found]));
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Project(project_id))
            .await
            .map_err(|_| StageError::Unavailable)?
        {
            return Err(StageError::Conflict(ARCHIVED_PROJECT));
        }
        let actor = Actor::of(context);
        let stage = self
            .repository
            .create(&context.tenant_id, project_id, name, actor, self.now())
            .await?;
        self.audited(context, &stage.id);
        Ok(stage)
    }

    pub async fn update(
        &self,
        context: &AuthContext,
        project_id: &str,
        stage_id: &str,
        change: StageChange,
    ) -> Result<StageItem, StageError> {
        if !is_id(project_id) || !is_id(stage_id) {
            return Err(StageError::NotFound);
        }
        let mut problems = Vec::new();
        if let Some(name) = &change.name {
            problems.extend(check_name("/name", name));
        }
        if change.release_of_record == Some(false) {
            problems.push(problem(
                "/releaseOfRecord",
                "can only be true: move the flag by setting it on another stage",
            ));
        }
        if change == StageChange::default() {
            problems.push(problem("", "give at least one field to change"));
        }
        if !problems.is_empty() {
            return Err(StageError::Invalid(problems));
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Project(project_id))
            .await
            .map_err(|_| StageError::Unavailable)?
        {
            return Err(StageError::Conflict(ARCHIVED_PROJECT));
        }
        let stage = self
            .repository
            .update(&context.tenant_id, project_id, stage_id, change, self.now())
            .await?;
        self.audited(context, &stage.id);
        Ok(stage)
    }

    pub async fn reorder(
        &self,
        context: &AuthContext,
        project_id: &str,
        ids: Vec<String>,
    ) -> Result<Vec<StageItem>, StageError> {
        if !is_id(project_id) {
            return Err(StageError::NotFound);
        }
        let mut problems = Vec::new();
        if ids.is_empty() || ids.len() > MAX_STAGES {
            problems.push(problem("/stageIds", "give between 1 and 20 stage IDs"));
        }
        for (index, id) in ids.iter().enumerate() {
            if !is_id(id) {
                problems.push(problem(&format!("/stageIds/{index}"), "not a stage ID"));
            }
        }
        if !problems.is_empty() {
            return Err(StageError::Invalid(problems));
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Project(project_id))
            .await
            .map_err(|_| StageError::Unavailable)?
        {
            return Err(StageError::Conflict(ARCHIVED_PROJECT));
        }
        let stages = self
            .repository
            .reorder(&context.tenant_id, project_id, ids, self.now())
            .await?;
        self.audited(context, project_id);
        Ok(stages)
    }
}
