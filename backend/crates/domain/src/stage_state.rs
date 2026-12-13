//! The derived stage state of a service version (REQ-EVT-004): a live `released`
//! event wins, then a live `skipped` event, then the newest live `planned` event
//! by `recordedAt`; with none the state is `notPlanned`. "Live" means not
//! superseded. Also the calendar check for planned dates.

use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Planned,
    Released,
    Skipped,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Released => "released",
            Self::Skipped => "skipped",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "planned" => Some(Self::Planned),
            "released" => Some(Self::Released),
            "skipped" => Some(Self::Skipped),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageState {
    NotPlanned,
    Planned,
    Released,
    Skipped,
}

impl StageState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotPlanned => "notPlanned",
            Self::Planned => "planned",
            Self::Released => "released",
            Self::Skipped => "skipped",
        }
    }
}

/// What the derivation needs to know about one event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventFacts {
    pub kind: EventKind,
    /// `YYYY-MM-DD`, on a `planned` event.
    pub planned_date: Option<String>,
    /// On a `released` event.
    pub actual_at: Option<SystemTime>,
    pub recorded_at: SystemTime,
    /// Another event supersedes this one.
    pub superseded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageStatus {
    pub state: StageState,
    pub planned_date: Option<String>,
    pub actual_at: Option<SystemTime>,
}

/// The state of one stage from all events of one version at that stage.
pub fn derive_status(events: &[EventFacts]) -> StageStatus {
    let live = || events.iter().filter(|e| !e.superseded);
    if let Some(released) = live().find(|e| e.kind == EventKind::Released) {
        return StageStatus {
            state: StageState::Released,
            planned_date: None,
            actual_at: released.actual_at,
        };
    }
    if live().any(|e| e.kind == EventKind::Skipped) {
        return StageStatus {
            state: StageState::Skipped,
            planned_date: None,
            actual_at: None,
        };
    }
    // Several live `planned` events: the newest by `recordedAt` gives the date.
    match live()
        .filter(|e| e.kind == EventKind::Planned)
        .max_by_key(|e| e.recorded_at)
    {
        Some(planned) => StageStatus {
            state: StageState::Planned,
            planned_date: planned.planned_date.clone(),
            actual_at: None,
        },
        None => StageStatus {
            state: StageState::NotPlanned,
            planned_date: None,
            actual_at: None,
        },
    }
}

/// A real calendar date written `YYYY-MM-DD`.
pub fn is_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let digits = |range: std::ops::Range<usize>| -> Option<u32> {
        let part = &text[range];
        part.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    let (Some(year), Some(month), Some(day)) = (digits(0..4), digits(5..7), digits(8..10)) else {
        return false;
    };
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return false,
    };
    year >= 1 && (1..=days).contains(&day)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    fn at(n: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(n)
    }

    fn planned(date: &str, n: u64, superseded: bool) -> EventFacts {
        EventFacts {
            kind: EventKind::Planned,
            planned_date: Some(date.to_owned()),
            actual_at: None,
            recorded_at: at(n),
            superseded,
        }
    }

    fn skipped(n: u64, superseded: bool) -> EventFacts {
        EventFacts {
            kind: EventKind::Skipped,
            planned_date: None,
            actual_at: None,
            recorded_at: at(n),
            superseded,
        }
    }

    fn released(actual: u64, n: u64, superseded: bool) -> EventFacts {
        EventFacts {
            kind: EventKind::Released,
            planned_date: None,
            actual_at: Some(at(actual)),
            recorded_at: at(n),
            superseded,
        }
    }

    #[test]
    fn no_events_is_not_planned() {
        let status = derive_status(&[]);
        assert_eq!(status.state, StageState::NotPlanned);
        assert!(status.planned_date.is_none() && status.actual_at.is_none());
    }

    #[test]
    fn the_newest_planned_event_gives_the_date() {
        let status = derive_status(&[
            planned("2027-01-12", 20, false),
            planned("2027-01-10", 10, false),
        ]);
        assert_eq!(status.state, StageState::Planned);
        assert_eq!(status.planned_date.as_deref(), Some("2027-01-12"));
    }

    #[test]
    fn skipped_beats_planned_and_released_beats_both() {
        assert_eq!(
            derive_status(&[planned("2027-01-10", 1, false), skipped(2, false)]).state,
            StageState::Skipped
        );
        let both = derive_status(&[skipped(1, false), released(50, 2, false)]);
        assert_eq!(both.state, StageState::Released);
        assert_eq!(both.actual_at, Some(at(50)));
        assert_eq!(
            derive_status(&[planned("2027-01-10", 1, false), released(5, 2, false)]).state,
            StageState::Released
        );
    }

    #[test]
    fn superseded_events_do_not_count() {
        // A released event that was superseded by a plan: the stage is planned again.
        let status = derive_status(&[released(5, 1, true), planned("2027-02-01", 2, false)]);
        assert_eq!(status.state, StageState::Planned);
        assert_eq!(status.planned_date.as_deref(), Some("2027-02-01"));
        assert_eq!(
            derive_status(&[skipped(1, true)]).state,
            StageState::NotPlanned
        );
        // The older plan is superseded, so the newer date is the only live one.
        let status = derive_status(&[
            planned("2027-01-10", 10, true),
            planned("2027-01-05", 5, false),
        ]);
        assert_eq!(status.planned_date.as_deref(), Some("2027-01-05"));
    }

    #[test]
    fn dates_are_real_calendar_dates() {
        for good in ["2027-01-15", "2028-02-29", "2000-02-29", "0001-01-01"] {
            assert!(is_date(good), "{good}");
        }
        for bad in [
            "2027-02-29",
            "1900-02-29",
            "2027-13-01",
            "2027-00-10",
            "2027-01-32",
            "2027-1-5",
            "20270115",
            "2027-01-1x",
            "",
            "2027-01-15T00:00",
            "+027-01-15",
        ] {
            assert!(!is_date(bad), "{bad}");
        }
    }

    #[test]
    fn kinds_round_trip() {
        for kind in [EventKind::Planned, EventKind::Released, EventKind::Skipped] {
            assert_eq!(EventKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(EventKind::parse("done"), None);
    }
}
