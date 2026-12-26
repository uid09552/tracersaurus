//! The staging board (task T4.4, REQ-BOARD-001 to 003): per service and stage,
//! the newest released and the next planned version of a project.
//!
//! The repository answers in one read: a page of active services with their
//! rules, and the live events of their versions. This module derives the cells
//! with the same rules as the version status ([`derive_status`]), so the board
//! and the version never disagree.

use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc, time::SystemTime};

use tracersaurus_domain::{EventFacts, StageState, TenantId, derive_status, sort_key};

use crate::{
    auth::AuthContext,
    projects::is_id,
    stage_rules::{Requirement, RuleInput},
    stages::{StageError, StageItem, StageRepository},
};

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The most services on one page.
pub const BOARD_LIMIT_MAX: u32 = 200;
pub const BOARD_LIMIT_DEFAULT: u32 = 50;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BoardError {
    /// The project is unknown, or in another tenant (404).
    NotFound,
    /// The cursor is not one this board made (400).
    BadCursor,
    /// The store cannot answer (503).
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardQuery {
    /// Count archived versions too.
    pub include_archived: bool,
    pub limit: u32,
    /// Name and ID of the last service of the page before.
    pub after: Option<(String, String)>,
}

impl Default for BoardQuery {
    fn default() -> Self {
        Self {
            include_archived: false,
            limit: BOARD_LIMIT_DEFAULT,
            after: None,
        }
    }
}

/// A service of the page and its stored rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardService {
    pub id: String,
    pub name: String,
    pub rules: Vec<RuleInput>,
}

/// One event of a version, as the derivation needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardEvent {
    pub stage_id: String,
    pub facts: EventFacts,
}

/// A version of a service on the page, with all its events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardVersion {
    pub id: String,
    pub service_id: String,
    pub version: String,
    pub events: Vec<BoardEvent>,
}

/// What the repository returns for one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardData {
    /// At most `limit + 1` active services by name and ID; the extra one says there is more.
    pub services: Vec<BoardService>,
    /// The versions of the first `limit` services.
    pub versions: Vec<BoardVersion>,
}

pub trait StagingBoardRepository: Send + Sync {
    /// Reads the page in one step. `NotFound` if the project is not in the tenant.
    fn page<'a>(
        &'a self,
        tenant: &'a TenantId,
        project_id: &'a str,
        query: &'a BoardQuery,
    ) -> Fut<'a, Result<BoardData, BoardError>>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleasedRef {
    pub service_version_id: String,
    pub version: String,
    pub actual_at: SystemTime,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedRef {
    pub service_version_id: String,
    pub version: String,
    /// `YYYY-MM-DD`.
    pub planned_date: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardCell {
    pub stage_id: String,
    pub requirement: Requirement,
    pub latest_released: Option<ReleasedRef>,
    pub next_planned: Option<PlannedRef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardRow {
    pub service_id: String,
    pub service_name: String,
    /// One per active stage, in stage order.
    pub cells: Vec<BoardCell>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub project_id: String,
    pub stages: Vec<StageItem>,
    pub rows: Vec<BoardRow>,
    /// Name and ID of the last row, when more services follow.
    pub next: Option<(String, String)>,
}

pub struct StagingBoard {
    stages: Arc<dyn StageRepository>,
    repository: Arc<dyn StagingBoardRepository>,
}

impl StagingBoard {
    pub fn new(
        stages: Arc<dyn StageRepository>,
        repository: Arc<dyn StagingBoardRepository>,
    ) -> Self {
        Self { stages, repository }
    }

    pub async fn get(
        &self,
        context: &AuthContext,
        project_id: &str,
        query: BoardQuery,
    ) -> Result<Board, BoardError> {
        if !is_id(project_id) {
            return Err(BoardError::NotFound);
        }
        let limit = query.limit.clamp(1, BOARD_LIMIT_MAX);
        let query = BoardQuery { limit, ..query };
        let stages = self
            .stages
            .list(&context.tenant_id, project_id, false)
            .await
            .map_err(|e| match e {
                StageError::NotFound => BoardError::NotFound,
                _ => BoardError::Unavailable,
            })?;
        let data = self
            .repository
            .page(&context.tenant_id, project_id, &query)
            .await?;
        Ok(build(project_id, stages, data, limit))
    }
}

fn build(project_id: &str, stages: Vec<StageItem>, data: BoardData, limit: u32) -> Board {
    let limit = limit as usize;
    let more = data.services.len() > limit;
    let services: Vec<&BoardService> = data.services.iter().take(limit).collect();
    let rows: Vec<BoardRow> = services
        .iter()
        .map(|service| row(service, &stages, &data.versions))
        .collect();
    let next = if more {
        services.last().map(|s| (s.name.clone(), s.id.clone()))
    } else {
        None
    };
    Board {
        project_id: project_id.to_owned(),
        stages,
        rows,
        next,
    }
}

fn row(service: &BoardService, stages: &[StageItem], versions: &[BoardVersion]) -> BoardRow {
    let own: Vec<&BoardVersion> = versions
        .iter()
        .filter(|v| v.service_id == service.id)
        .collect();
    let cells = stages
        .iter()
        .map(|stage| {
            let requirement = service
                .rules
                .iter()
                .find(|r| r.stage_id == stage.id)
                .map_or(Requirement::Optional, |r| r.requirement);
            cell(&stage.id, requirement, &own)
        })
        .collect();
    BoardRow {
        service_id: service.id.clone(),
        service_name: service.name.clone(),
        cells,
    }
}

/// The total order of versions (glossary section 3): parseable ones above unparseable.
fn rank(version: &str) -> (bool, String) {
    let key = sort_key(version);
    (key.parseable, key.key)
}

fn cell(stage_id: &str, requirement: Requirement, versions: &[&BoardVersion]) -> BoardCell {
    let mut released: Option<(SystemTime, (bool, String), ReleasedRef)> = None;
    let mut planned: Option<(String, (bool, String), PlannedRef)> = None;
    let mut by_version: HashMap<&str, Vec<EventFacts>> = HashMap::new();
    for version in versions {
        let facts: Vec<EventFacts> = version
            .events
            .iter()
            .filter(|e| e.stage_id == stage_id)
            .map(|e| e.facts.clone())
            .collect();
        by_version.insert(&version.id, facts);
    }
    for version in versions {
        let facts = by_version
            .get(version.id.as_str())
            .map_or(&[][..], Vec::as_slice);
        let status = derive_status(facts);
        let order = rank(&version.version);
        match (status.state, status.actual_at, status.planned_date) {
            // A rolled back version is not published here (REQ-BOARD-004).
            (StageState::Released, Some(at), _) if status.rolled_back_at.is_none() => {
                // Newest time wins; equal times go to the higher version.
                let better = released
                    .as_ref()
                    .is_none_or(|(t, o, _)| (at, &order) > (*t, o));
                if better {
                    released = Some((
                        at,
                        order,
                        ReleasedRef {
                            service_version_id: version.id.clone(),
                            version: version.version.clone(),
                            actual_at: at,
                        },
                    ));
                }
            }
            (StageState::Planned, _, Some(date)) => {
                // Earliest date wins; equal dates go to the lower version.
                let better = planned
                    .as_ref()
                    .is_none_or(|(d, o, _)| (&date, &order) < (d, o));
                if better {
                    planned = Some((
                        date.clone(),
                        order,
                        PlannedRef {
                            service_version_id: version.id.clone(),
                            version: version.version.clone(),
                            planned_date: date,
                        },
                    ));
                }
            }
            _ => {}
        }
    }
    BoardCell {
        stage_id: stage_id.to_owned(),
        requirement,
        latest_released: released.map(|(_, _, r)| r),
        next_planned: planned.map(|(_, _, p)| p),
    }
}
