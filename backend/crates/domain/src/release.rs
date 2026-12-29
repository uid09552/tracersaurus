//! Release status, next stage and link state (REQ-REL-002, REQ-REL-003): pure
//! functions of the derived stage states and of "today". The rules are those of
//! `docs/designs/releases-overview.md`.

use crate::{StageState, days_between};

/// A release counts as due soon when its next stage is planned today or in the
/// six days after.
const DUE_SOON_DAYS: i64 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseStatus {
    Open,
    Overdue,
    Released,
}

impl ReleaseStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Overdue => "overdue",
            Self::Released => "released",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Open, Self::Overdue, Self::Released]
            .into_iter()
            .find(|status| status.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkState {
    Ready,
    Waiting,
    AtRisk,
}

impl LinkState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Waiting => "waiting",
            Self::AtRisk => "atRisk",
        }
    }
}

/// One active stage of a release, with its derived state. The stages of a
/// release are given in stage order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseStage {
    pub stage_id: String,
    pub stage_name: String,
    pub release_of_record: bool,
    pub mandatory: bool,
    pub state: StageState,
    /// `YYYY-MM-DD`, while the state is `planned`.
    pub planned_date: Option<String>,
    /// The released version was taken back from the stage.
    pub rolled_back: bool,
}

/// How one release stands against another it depends on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    pub state: LinkState,
    /// The first stage, in stage order, that gave the state.
    pub stage_name: String,
    /// The planned date of the release depended on at that stage.
    pub planned_date: Option<String>,
}

impl ReleaseStage {
    /// Released and not rolled back.
    fn published(&self) -> bool {
        self.state == StageState::Released && !self.rolled_back
    }

    /// Published there, or skipped.
    fn done(&self) -> bool {
        self.published() || self.state == StageState::Skipped
    }
}

/// The status of a release, first match wins: `overdue` with a planned date
/// before today; `released` when published at the release-of-record stage, every
/// mandatory stage done and nothing planned; `open` otherwise.
pub fn release_status(stages: &[ReleaseStage], today: &str) -> ReleaseStatus {
    let planned = |s: &&ReleaseStage| s.state == StageState::Planned;
    if stages
        .iter()
        .filter(planned)
        .any(|s| s.planned_date.as_deref().is_some_and(|date| date < today))
    {
        return ReleaseStatus::Overdue;
    }
    let released = stages.iter().any(|s| s.release_of_record && s.published())
        && stages.iter().all(|s| !s.mandatory || s.done())
        && !stages.iter().any(|s| planned(&s));
    if released {
        ReleaseStatus::Released
    } else {
        ReleaseStatus::Open
    }
}

/// The planned stage with the earliest date, ties in stage order.
pub fn next_stage(stages: &[ReleaseStage]) -> Option<&ReleaseStage> {
    stages
        .iter()
        .filter(|s| s.state == StageState::Planned && s.planned_date.is_some())
        .min_by(|a, b| a.planned_date.cmp(&b.planned_date))
}

/// Whether the next planned date is today or in the six days after.
pub fn is_due_soon(next: Option<&str>, today: &str) -> bool {
    next.and_then(|date| days_between(today, date))
        .is_some_and(|days| (0..=DUE_SOON_DAYS).contains(&days))
}

/// How the provider stands at one stage the consumer has planned for `date`.
fn at_stage(
    wanted: &ReleaseStage,
    date: &str,
    provider: &[ReleaseStage],
    same_project: bool,
    today: &str,
) -> (LinkState, Option<String>) {
    let found = provider.iter().position(|p| {
        if same_project {
            p.stage_id == wanted.stage_id
        } else {
            p.stage_name.to_lowercase() == wanted.stage_name.to_lowercase()
        }
    });
    let Some((stage, later)) = found.and_then(|at| provider.get(at..)?.split_first()) else {
        return (LinkState::Ready, None);
    };
    let planned = stage.planned_date.clone();
    let fine = stage.done()
        || later.iter().any(ReleaseStage::published)
        || (stage.state == StageState::NotPlanned && !stage.mandatory);
    let state = if fine {
        LinkState::Ready
    } else if stage.state == StageState::Planned
        && planned.as_deref().is_some_and(|p| p >= today && p <= date)
    {
        LinkState::Waiting
    } else {
        LinkState::AtRisk
    };
    (state, planned)
}

/// The state of the link from `consumer` to `provider`: the worst over the
/// stages the consumer has planned, naming the first stage that gave it.
/// `None` when the consumer has nothing planned.
pub fn link_state(
    consumer: &[ReleaseStage],
    provider: &[ReleaseStage],
    same_project: bool,
    today: &str,
) -> Option<Comparison> {
    let rank = |state: LinkState| match state {
        LinkState::Ready => 0,
        LinkState::Waiting => 1,
        LinkState::AtRisk => 2,
    };
    let mut worst: Option<Comparison> = None;
    for wanted in consumer.iter().filter(|s| s.state == StageState::Planned) {
        let Some(date) = wanted.planned_date.as_deref() else {
            continue;
        };
        let (state, planned_date) = at_stage(wanted, date, provider, same_project, today);
        if worst.as_ref().is_none_or(|w| rank(state) > rank(w.state)) {
            worst = Some(Comparison {
                state,
                stage_name: wanted.stage_name.clone(),
                planned_date,
            });
        }
    }
    worst
}

#[cfg(test)]
#[path = "release_tests.rs"]
mod tests;
