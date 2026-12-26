//! The staging board (task T4.4, REQ-BOARD-001 to 006): per service and stage,
//! the newest released and the next planned version of a project, or what was
//! published at a time (`asOf`).
//!
//! The repository answers in one read: a page of active services with their
//! rules, and the live events of their versions. This module derives the cells
//! with the same rules as the version status ([`derive_status`]), so the board
//! and the version never disagree.

use std::{collections::HashMap, future::Future, pin::Pin, sync::Arc, time::SystemTime};

use tracersaurus_domain::{
    EventFacts, StageState, TenantId, derive_status, published_at, sort_key, truncate_to_micros,
};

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
    /// Show what was published at this time, by the events as they are
    /// corrected today, without planned versions (REQ-BOARD-005). Versions,
    /// services and stages archived since count when they were published then
    /// (REQ-BOARD-006), so `include_archived` has no effect.
    pub as_of: Option<SystemTime>,
}

impl Default for BoardQuery {
    fn default() -> Self {
        Self {
            include_archived: false,
            limit: BOARD_LIMIT_DEFAULT,
            after: None,
            as_of: None,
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
    /// At most `limit + 1` services by name and ID; the extra one says there is
    /// more. Active ones, and with `as_of` also the archived ones that had a
    /// published version then.
    pub services: Vec<BoardService>,
    /// The versions of the first `limit` services.
    pub versions: Vec<BoardVersion>,
    /// With `as_of`: the IDs of the archived stages to which a version of any
    /// service of the project was published then. Empty without it.
    pub past_stages: Vec<String>,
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
    /// One per stage of the board, in stage order.
    pub cells: Vec<BoardCell>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Board {
    pub project_id: String,
    pub stages: Vec<StageItem>,
    pub rows: Vec<BoardRow>,
    /// Name and ID of the last row, when more services follow.
    pub next: Option<(String, String)>,
    /// The time the board shows; `None` for the current board.
    pub as_of: Option<SystemTime>,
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
        // Stored times have microseconds, so this changes no answer.
        let as_of = query.as_of.map(truncate_to_micros);
        let query = BoardQuery {
            limit,
            as_of,
            ..query
        };
        let stages = self
            .stages
            .list(&context.tenant_id, project_id, as_of.is_some())
            .await
            .map_err(|e| match e {
                StageError::NotFound => BoardError::NotFound,
                _ => BoardError::Unavailable,
            })?;
        let data = self
            .repository
            .page(&context.tenant_id, project_id, &query)
            .await?;
        Ok(build(project_id, stages, data, &query))
    }
}

fn build(
    project_id: &str,
    mut stages: Vec<StageItem>,
    data: BoardData,
    query: &BoardQuery,
) -> Board {
    stages.retain(|s| !s.archived || data.past_stages.contains(&s.id));
    let limit = query.limit as usize;
    let more = data.services.len() > limit;
    let services: Vec<&BoardService> = data.services.iter().take(limit).collect();
    let rows: Vec<BoardRow> = services
        .iter()
        .map(|service| row(service, &stages, &data.versions, query.as_of))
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
        as_of: query.as_of,
    }
}

fn row(
    service: &BoardService,
    stages: &[StageItem],
    versions: &[BoardVersion],
    as_of: Option<SystemTime>,
) -> BoardRow {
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
            cell(&stage.id, requirement, &own, as_of)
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

fn cell(
    stage_id: &str,
    requirement: Requirement,
    versions: &[&BoardVersion],
    as_of: Option<SystemTime>,
) -> BoardCell {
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
        // The release under which the version is published, and its plan. The
        // past has no plans (REQ-BOARD-005).
        let (at, planned_date) = match as_of {
            Some(time) => (published_at(facts, time), None),
            None => {
                let status = derive_status(facts);
                // A rolled back version is not published here (REQ-BOARD-004).
                let at = status.actual_at.filter(|_| status.rolled_back_at.is_none());
                let date = status
                    .planned_date
                    .filter(|_| status.state == StageState::Planned);
                (at, date)
            }
        };
        let order = rank(&version.version);
        match (at, planned_date) {
            (Some(at), _) => {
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
            (None, Some(date)) => {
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
            (None, None) => {}
        }
    }
    BoardCell {
        stage_id: stage_id.to_owned(),
        requirement,
        latest_released: released.map(|(_, _, r)| r),
        next_planned: planned.map(|(_, _, p)| p),
    }
}
