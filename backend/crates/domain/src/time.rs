//! Timestamps the way the contract writes them: RFC 3339, UTC, microseconds
//! (the precision Postgres keeps).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// `at` cut to whole microseconds, so a value read back from the database
/// equals the value that was written.
pub fn truncate_to_micros(at: SystemTime) -> SystemTime {
    match at.duration_since(UNIX_EPOCH) {
        Ok(since) => UNIX_EPOCH + Duration::from_micros(micros(since)),
        Err(_) => at,
    }
}

fn micros(since: Duration) -> u64 {
    u64::try_from(since.as_micros()).unwrap_or(u64::MAX)
}

/// Microseconds since 1970-01-01T00:00:00Z (0 before it).
pub fn unix_micros(at: SystemTime) -> u64 {
    at.duration_since(UNIX_EPOCH).map_or(0, micros)
}

/// `2026-12-13T08:30:00.123456Z`; the fraction is left out when it is zero.
pub fn rfc3339(at: SystemTime) -> String {
    let total = unix_micros(at);
    let (secs, frac) = (total / 1_000_000, total % 1_000_000);
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil_from_days(i64::try_from(days).unwrap_or(0));
    let (h, m, s) = (rest / 3600, rest % 3600 / 60, rest % 60);
    let mut out = format!("{year:04}-{month:02}-{day:02}T{h:02}:{m:02}:{s:02}");
    if frac != 0 {
        let fraction = format!("{frac:06}");
        out.push('.');
        out.push_str(fraction.trim_end_matches('0'));
    }
    out.push('Z');
    out
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64, micros: u32) -> SystemTime {
        UNIX_EPOCH + Duration::new(secs, micros * 1000)
    }

    #[test]
    fn formats_the_epoch() {
        assert_eq!(rfc3339(UNIX_EPOCH), "1970-01-01T00:00:00Z");
    }

    #[test]
    fn formats_known_instants() {
        assert_eq!(rfc3339(at(1_800_000_000, 0)), "2027-01-15T08:00:00Z");
        assert_eq!(rfc3339(at(951_782_400, 0)), "2000-02-29T00:00:00Z"); // a leap day
        assert_eq!(
            rfc3339(at(1_767_225_599, 999_999)),
            "2025-12-31T23:59:59.999999Z"
        );
    }

    #[test]
    fn keeps_the_fraction_without_trailing_zeros() {
        assert_eq!(rfc3339(at(0, 500_000)), "1970-01-01T00:00:00.5Z");
        assert_eq!(rfc3339(at(0, 120)), "1970-01-01T00:00:00.00012Z");
    }

    #[test]
    fn truncation_keeps_whole_microseconds() {
        let precise = UNIX_EPOCH + Duration::new(10, 123_456_789);
        assert_eq!(unix_micros(truncate_to_micros(precise)), 10_123_456);
        assert_eq!(truncate_to_micros(UNIX_EPOCH), UNIX_EPOCH);
    }
}
