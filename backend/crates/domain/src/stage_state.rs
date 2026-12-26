//! The derived stage state of a service version (REQ-EVT-004): a live `released`
//! event wins, then a live `skipped` event, then the newest live `planned` event
//! by `recordedAt`; with none the state is `notPlanned`. "Live" means not
//! superseded. A `rolledBack` event ends a publication without changing the
//! state (REQ-EVT-011, 012). Also the calendar check for planned dates.

use std::time::SystemTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Planned,
    Released,
    Skipped,
    RolledBack,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Released => "released",
            Self::Skipped => "skipped",
            Self::RolledBack => "rolledBack",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "planned" => Some(Self::Planned),
            "released" => Some(Self::Released),
            "skipped" => Some(Self::Skipped),
            "rolledBack" => Some(Self::RolledBack),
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
    /// On a `released` or `rolledBack` event.
    pub actual_at: Option<SystemTime>,
    pub recorded_at: SystemTime,
    /// Another event supersedes this one.
    pub superseded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StageStatus {
    pub state: StageState,
    pub planned_date: Option<String>,
    /// The time of the newest release.
    pub actual_at: Option<SystemTime>,
    /// Set while a released version is rolled back from the stage.
    pub rolled_back_at: Option<SystemTime>,
}

/// A time during which a version is published to a stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Publication {
    pub released_at: SystemTime,
    /// `None` while it is published.
    pub rolled_back_at: Option<SystemTime>,
}

/// The live releases and rollbacks of one stage, ordered by actual time, then
/// `recordedAt`.
fn sequence(events: &[EventFacts]) -> Vec<(SystemTime, EventKind)> {
    let mut found: Vec<_> = events
        .iter()
        .filter(|e| !e.superseded && matches!(e.kind, EventKind::Released | EventKind::RolledBack))
        .filter_map(|e| Some((e.actual_at?, e.recorded_at, e.kind)))
        .collect();
    found.sort_by_key(|(actual, recorded, _)| (*actual, *recorded));
    found.into_iter().map(|(at, _, kind)| (at, kind)).collect()
}

/// The publications of one stage, oldest first, from all events of one version
/// at that stage. Of two releases with the same time one counts. The database
/// trigger of `stage_publications` follows the same rule.
pub fn publications(events: &[EventFacts]) -> Vec<Publication> {
    let sequence = sequence(events);
    sequence
        .iter()
        .enumerate()
        .filter_map(|(i, &(released_at, kind))| {
            let next = sequence.get(i + 1);
            if kind != EventKind::Released || next == Some(&(released_at, EventKind::Released)) {
                return None;
            }
            Some(Publication {
                released_at,
                rolled_back_at: next
                    .filter(|(_, kind)| *kind == EventKind::RolledBack)
                    .map(|(at, _)| *at),
            })
        })
        .collect()
}

/// When the release was made under which one version was published to a stage
/// at `at`, by the events as they are corrected today (REQ-BOARD-005); `None`
/// if it was not published then. `events` are those of one version at one stage.
pub fn published_at(events: &[EventFacts], at: SystemTime) -> Option<SystemTime> {
    publications(events)
        .into_iter()
        .rfind(|p| p.released_at <= at && p.rolled_back_at.is_none_or(|back| back > at))
        .map(|p| p.released_at)
}

/// Whether releases and rollbacks alternate, starting with a release
/// (REQ-EVT-012). Two releases with the same time count as one.
pub fn alternates(events: &[EventFacts]) -> bool {
    let mut published = None;
    sequence(events).into_iter().all(|(at, kind)| match kind {
        EventKind::RolledBack => published.take().is_some(),
        _ => published.replace(at).is_none_or(|earlier| earlier == at),
    })
}

/// The state of one stage from all events of one version at that stage.
pub fn derive_status(events: &[EventFacts]) -> StageStatus {
    let live = || events.iter().filter(|e| !e.superseded);
    if let Some(newest) = publications(events).last() {
        return StageStatus {
            state: StageState::Released,
            planned_date: None,
            actual_at: Some(newest.released_at),
            rolled_back_at: newest.rolled_back_at,
        };
    }
    if live().any(|e| e.kind == EventKind::Skipped) {
        return StageStatus {
            state: StageState::Skipped,
            planned_date: None,
            actual_at: None,
            rolled_back_at: None,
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
            rolled_back_at: None,
        },
        None => StageStatus {
            state: StageState::NotPlanned,
            planned_date: None,
            actual_at: None,
            rolled_back_at: None,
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

    fn rolled_back(actual: u64, n: u64, superseded: bool) -> EventFacts {
        EventFacts {
            kind: EventKind::RolledBack,
            planned_date: None,
            actual_at: Some(at(actual)),
            recorded_at: at(n),
            superseded,
        }
    }

    fn period(from: u64, to: Option<u64>) -> Publication {
        Publication {
            released_at: at(from),
            rolled_back_at: to.map(at),
        }
    }

    #[test]
    fn a_publication_lasts_from_a_release_to_the_next_rollback() {
        // Ordered by actual time, not by the order of the events.
        let events = [
            released(30, 3, false),
            rolled_back(20, 2, false),
            released(10, 1, false),
        ];
        assert_eq!(
            publications(&events),
            [period(10, Some(20)), period(30, None)]
        );
        assert!(alternates(&events));
        let status = derive_status(&events);
        assert_eq!(status.state, StageState::Released);
        assert_eq!(status.actual_at, Some(at(30)));
        assert_eq!(status.rolled_back_at, None);
    }

    #[test]
    fn a_rolled_back_stage_stays_released() {
        let events = [
            planned("2027-01-10", 1, false),
            released(10, 2, false),
            rolled_back(20, 3, false),
            planned("2027-02-01", 4, false),
        ];
        let status = derive_status(&events);
        assert_eq!(status.state, StageState::Released);
        assert_eq!(status.actual_at, Some(at(10)));
        assert_eq!(status.rolled_back_at, Some(at(20)));
    }

    #[test]
    fn releases_and_rollbacks_alternate_starting_with_a_release() {
        // At equal times the one recorded first comes first.
        assert!(alternates(&[
            released(10, 1, false),
            rolled_back(10, 2, false)
        ]));
        for broken in [
            vec![rolled_back(10, 1, false)],
            vec![released(20, 1, false), rolled_back(10, 2, false)],
            vec![released(10, 1, false), released(20, 2, false)],
            vec![
                released(10, 1, false),
                rolled_back(20, 2, false),
                rolled_back(30, 3, false),
            ],
            // A release moved to the time of its rollback comes after it.
            vec![rolled_back(20, 1, false), released(20, 2, false)],
        ] {
            assert!(!alternates(&broken), "{broken:?}");
        }
        assert!(alternates(&[]));
    }

    #[test]
    fn a_superseded_rollback_or_release_does_not_count() {
        // The rollback never happened: the release that supersedes it has the
        // time of the release it ended, and both count as one.
        let events = [
            released(10, 1, false),
            rolled_back(20, 2, true),
            released(10, 3, false),
        ];
        assert!(alternates(&events));
        assert_eq!(publications(&events), [period(10, None)]);
        assert_eq!(derive_status(&events).rolled_back_at, None);
        // A corrected rollback time.
        let events = [
            released(10, 1, false),
            rolled_back(20, 2, true),
            rolled_back(25, 3, false),
        ];
        assert_eq!(publications(&events), [period(10, Some(25))]);
    }

    /// REQ-BOARD-005: a version is published from the release on, and no longer
    /// from the rollback on.
    #[test]
    fn what_was_published_at_a_time() {
        let events = [
            released(10, 1, false),
            rolled_back(20, 2, false),
            released(30, 3, false),
        ];
        for (when, expected) in [
            (9, None),
            (10, Some(10)),
            (19, Some(10)),
            (20, None),
            (30, Some(30)),
            (1000, Some(30)),
        ] {
            assert_eq!(
                published_at(&events, at(when)),
                expected.map(at),
                "at {when}"
            );
        }
        // A correction entered later counts: the superseded release does not.
        let events = [released(10, 1, true), released(15, 2, false)];
        assert_eq!(published_at(&events, at(12)), None);
        assert_eq!(published_at(&events, at(15)), Some(at(15)));
        assert_eq!(published_at(&[skipped(1, false)], at(50)), None);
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
        for kind in [
            EventKind::Planned,
            EventKind::Released,
            EventKind::Skipped,
            EventKind::RolledBack,
        ] {
            assert_eq!(EventKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(EventKind::parse("done"), None);
    }
}
