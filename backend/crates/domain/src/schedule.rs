//! Schedule rules (REQ-SCH-001, REQ-SCH-002): the planned date an entry shows,
//! and when it is late. Pure functions of the live events and of "today".

use std::time::SystemTime;

use crate::{EventFacts, EventKind, StageState, rfc3339};

/// The planned date of a stage: the newest live `planned` event by `recordedAt`.
/// It stays known after the stage is released or skipped, because lateness
/// of a release is measured against it.
pub fn planned_date(events: &[EventFacts]) -> Option<String> {
    events
        .iter()
        .filter(|e| !e.superseded && e.kind == EventKind::Planned)
        .max_by_key(|e| e.recorded_at)
        .and_then(|e| e.planned_date.clone())
}

/// The UTC calendar date (`YYYY-MM-DD`) of an instant.
pub fn utc_date(at: SystemTime) -> String {
    rfc3339(at)[..10].to_owned()
}

/// Whether an entry is late. `today` is a `YYYY-MM-DD` date in UTC.
///
/// With no planned date it never is. A stage still `planned` is late when its
/// date lies before today. A released stage is late when it was released on a
/// later UTC date than planned. Skipped and unplanned stages are not late.
pub fn is_late(
    state: StageState,
    planned: Option<&str>,
    actual_at: Option<SystemTime>,
    today: &str,
) -> bool {
    let Some(planned) = planned else {
        return false;
    };
    match state {
        StageState::Planned => planned < today,
        StageState::Released => actual_at.is_some_and(|at| utc_date(at).as_str() > planned),
        StageState::Skipped | StageState::NotPlanned => false,
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;
    use crate::parse_rfc3339;

    fn at(text: &str) -> SystemTime {
        parse_rfc3339(text).unwrap_or(UNIX_EPOCH)
    }

    fn planned_event(date: &str, recorded: u64, superseded: bool) -> EventFacts {
        EventFacts {
            kind: EventKind::Planned,
            planned_date: Some(date.to_owned()),
            actual_at: None,
            recorded_at: UNIX_EPOCH + Duration::from_secs(recorded),
            superseded,
        }
    }

    #[test]
    fn the_planned_date_is_the_newest_live_one() {
        let events = [
            planned_event("2027-01-10", 1, true),
            planned_event("2027-01-14", 2, false),
            planned_event("2027-01-12", 1, false),
        ];
        assert_eq!(planned_date(&events).as_deref(), Some("2027-01-14"));
        assert_eq!(planned_date(&[]), None);
        assert_eq!(planned_date(&[planned_event("2027-01-10", 1, true)]), None);
    }

    #[test]
    fn lateness_follows_the_glossary_table() {
        let today = "2027-01-20";
        let cases: [(StageState, Option<&str>, Option<&str>, bool); 9] = [
            (StageState::Planned, Some("2027-01-15"), None, true),
            (StageState::Planned, Some("2027-01-25"), None, false),
            (StageState::Planned, Some("2027-01-20"), None, false),
            (
                StageState::Released,
                Some("2027-01-15"),
                Some("2027-01-15T23:59:00Z"),
                false,
            ),
            (
                StageState::Released,
                Some("2027-01-15"),
                Some("2027-01-16T00:01:00Z"),
                true,
            ),
            (
                StageState::Released,
                Some("2027-01-15"),
                Some("2027-01-14T10:00:00Z"),
                false,
            ),
            (
                StageState::Released,
                None,
                Some("2027-01-16T09:30:00Z"),
                false,
            ),
            (StageState::Skipped, Some("2027-01-01"), None, false),
            (StageState::NotPlanned, None, None, false),
        ];
        for (state, planned, actual, late) in cases {
            let got = is_late(state, planned, actual.map(at), today);
            assert_eq!(got, late, "{state:?} {planned:?} {actual:?}");
        }
    }
}
