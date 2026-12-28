//! Stage rules per service (task T3.3, REQ-SVC-005 and REQ-SVC-006): whether a
//! stage is mandatory or optional for a service. A stage without a stored rule
//! is optional (ADR 0001, F2).
//!
//! The rules of a service are replaced as a whole. Their ETag is a counter that
//! every replacement bumps; the repository compares and bumps it in one step.
//! Order of checks: the service (404), `If-Match` missing (428), malformed (400)
//! or stale (412), then the body (422).

use std::{collections::HashSet, future::Future, pin::Pin, sync::Arc};

use tracersaurus_domain::{FieldProblem, TenantId};

use crate::read_only::{ArchivedProjects, Owner};
use crate::{
    auth::AuthContext,
    ports::{AuditAction, AuditEvent, AuditLog},
    projects::{is_id, well_formed},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The contract allows at most this many rules (one per stage).
pub const RULES_MAX: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Requirement {
    Mandatory,
    Optional,
}

impl Requirement {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mandatory => "mandatory",
            Self::Optional => "optional",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "mandatory" => Some(Self::Mandatory),
            "optional" => Some(Self::Optional),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleInput {
    pub stage_id: String,
    pub requirement: Requirement,
}

/// What the repository knows about one service's rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesState {
    /// The IDs of the active stages of the service's project, in order.
    pub stages: Vec<String>,
    /// The stored rules (of any stage, archived ones included).
    pub stored: Vec<RuleInput>,
    /// Bumped by every replacement.
    pub rev: i64,
}

/// One rule per active stage, and the ETag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesView {
    pub items: Vec<RuleInput>,
    pub rev: i64,
}

impl RulesView {
    pub fn etag(&self) -> String {
        format!("\"{}\"", self.rev)
    }

    fn of(state: &RulesState) -> Self {
        let items = state
            .stages
            .iter()
            .map(|id| RuleInput {
                stage_id: id.clone(),
                requirement: state
                    .stored
                    .iter()
                    .find(|r| &r.stage_id == id)
                    .map_or(Requirement::Optional, |r| r.requirement),
            })
            .collect();
        Self {
            items,
            rev: state.rev,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StageRuleError {
    /// A rule is broken (422).
    Invalid(Vec<FieldProblem>),
    /// Unknown, or in another tenant (404).
    NotFound,
    PreconditionRequired,
    BadIfMatch,
    PreconditionFailed,
    /// The project is archived and takes no writes (409).
    ProjectArchived,
    /// The store could not be reached. The cause is in the log (503).
    Unavailable,
}

/// Where stage rules are kept. Every call is for one tenant.
pub trait StageRuleRepository: ArchivedProjects {
    /// `None` if the service is not in the tenant.
    fn load<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
    ) -> Fut<'a, Result<Option<RulesState>, StageRuleError>>;

    /// Replaces the stored rules and bumps the counter if it is still
    /// `expected_rev`, in one step: `NotFound` or `PreconditionFailed` otherwise.
    fn replace<'a>(
        &'a self,
        tenant: &'a TenantId,
        service_id: &'a str,
        expected_rev: i64,
        items: Vec<RuleInput>,
    ) -> Fut<'a, Result<RulesState, StageRuleError>>;
}

/// The stage-rule use cases.
pub struct StageRules {
    repository: Arc<dyn StageRuleRepository>,
    audit: Arc<dyn AuditLog>,
}

fn rev_of(etag: &str) -> Option<i64> {
    etag.strip_prefix('"')?.strip_suffix('"')?.parse().ok()
}

impl StageRules {
    pub fn new(repository: Arc<dyn StageRuleRepository>, audit: Arc<dyn AuditLog>) -> Self {
        Self { repository, audit }
    }

    async fn state(
        &self,
        context: &AuthContext,
        service_id: &str,
    ) -> Result<RulesState, StageRuleError> {
        if !is_id(service_id) {
            return Err(StageRuleError::NotFound);
        }
        self.repository
            .load(&context.tenant_id, service_id)
            .await?
            .ok_or(StageRuleError::NotFound)
    }

    pub async fn get(
        &self,
        context: &AuthContext,
        service_id: &str,
    ) -> Result<RulesView, StageRuleError> {
        Ok(RulesView::of(&self.state(context, service_id).await?))
    }

    /// `if_match` is the raw header value, if the request had one.
    pub async fn set(
        &self,
        context: &AuthContext,
        service_id: &str,
        if_match: Option<&str>,
        items: Vec<RuleInput>,
    ) -> Result<RulesView, StageRuleError> {
        let state = self.state(context, service_id).await?;
        let expected = if_match.ok_or(StageRuleError::PreconditionRequired)?;
        if !well_formed(expected) {
            return Err(StageRuleError::BadIfMatch);
        }
        // A well-formed ETag that is not a counter can never be current.
        if rev_of(expected) != Some(state.rev) {
            return Err(StageRuleError::PreconditionFailed);
        }
        if self
            .repository
            .in_archived_project(&context.tenant_id, Owner::Service(service_id))
            .await
            .map_err(|_| StageRuleError::Unavailable)?
        {
            return Err(StageRuleError::ProjectArchived);
        }
        let problems = check(&items, &state.stages);
        if !problems.is_empty() {
            return Err(StageRuleError::Invalid(problems));
        }
        let stored = self
            .repository
            .replace(&context.tenant_id, service_id, state.rev, items)
            .await?;
        self.audit.record(&AuditEvent {
            action: AuditAction::Write,
            success: true,
            tenant_id: Some(context.tenant_id.to_string()),
            user: Some(context.user_id.clone()),
            trace_id: None,
            resource: Some("stageRules".to_owned()),
            resource_id: Some(service_id.to_owned()),
        });
        Ok(RulesView::of(&stored))
    }
}

/// Only active stages of the service's project, each at most once, at most 20.
fn check(items: &[RuleInput], active: &[String]) -> Vec<FieldProblem> {
    let mut problems = Vec::new();
    if items.len() > RULES_MAX {
        problems.push(FieldProblem {
            pointer: "/items".to_owned(),
            message: "at most 20 rules".to_owned(),
        });
        return problems;
    }
    let mut seen = HashSet::new();
    for (index, item) in items.iter().enumerate() {
        let pointer = format!("/items/{index}/stageId");
        if !is_id(&item.stage_id) || !active.contains(&item.stage_id) {
            problems.push(FieldProblem {
                pointer,
                message: "must be an active stage of the service's project".to_owned(),
            });
        } else if !seen.insert(item.stage_id.as_str()) {
            problems.push(FieldProblem {
                pointer,
                message: "appears more than once".to_owned(),
            });
        }
    }
    problems
}
