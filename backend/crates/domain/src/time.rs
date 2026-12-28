//! Timestamps the way the contract writes them: RFC 3339, UTC, microseconds
//! (the precision Postgres keeps).

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Why [`parse_rfc3339`] refused a text. Longer fractions are valid RFC 3339,
/// so the limit is named.
pub const NOT_A_TIME: &str = "must be an RFC 3339 time with at most 6 fraction digits";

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

/// 9999-12-31T23:59:59Z in seconds since 1970: RFC 3339 years have four digits.
const LAST_SECOND: i64 = 253_402_300_799;

/// Parses an RFC 3339 timestamp (`2027-01-16T09:30:00Z`, with an optional fraction
/// of up to 6 digits and a `Z` or `+hh:mm` / `-hh:mm` offset). `None` if it is
/// not one, or its UTC value lies before 1970 or after the year 9999.
pub fn parse_rfc3339(text: &str) -> Option<SystemTime> {
    let b = text.as_bytes();
    if b.len() < 20 || !text.is_ascii() || b[10] != b'T' && b[10] != b't' {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = text.get(range)?;
        part.bytes()
            .all(|c| c.is_ascii_digit())
            .then(|| part.parse().ok())?
    };
    if !crate::is_date(&text[..10]) || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hour, minute, second) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut at = 19;
    let mut micros = 0i64;
    if b[at] == b'.' {
        let digits = text[at + 1..]
            .bytes()
            .take_while(u8::is_ascii_digit)
            .count();
        if digits == 0 || digits > 6 {
            return None;
        }
        micros = num(at + 1..at + 1 + digits)? * 10i64.pow(u32::try_from(6 - digits).ok()?);
        at += 1 + digits;
    }
    let offset = match &text[at..] {
        "Z" | "z" => 0,
        rest if rest.len() == 6 && (rest.starts_with('+') || rest.starts_with('-')) => {
            if &rest[3..4] != ":" {
                return None;
            }
            let (h, m) = (num(at + 1..at + 3)?, num(at + 4..at + 6)?);
            if h > 23 || m > 59 {
                return None;
            }
            let secs = h * 3600 + m * 60;
            if rest.starts_with('+') { secs } else { -secs }
        }
        _ => return None,
    };
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3600 + minute * 60 + second.min(59) - offset;
    if secs > LAST_SECOND {
        return None;
    }
    let total = secs.checked_mul(1_000_000)?.checked_add(micros)?;
    Some(UNIX_EPOCH + Duration::from_micros(u64::try_from(total).ok()?))
}

/// Days from the date `from` to the date `to` (both `YYYY-MM-DD`); `None` if either is not a date.
pub fn days_between(from: &str, to: &str) -> Option<i64> {
    let days = |text: &str| -> Option<i64> {
        if !crate::stage_state::is_date(text) {
            return None;
        }
        let (y, m, d) = (
            text[0..4].parse().ok()?,
            text[5..7].parse().ok()?,
            text[8..10].parse().ok()?,
        );
        Some(days_from_civil(y, m, d))
    };
    Some(days(to)? - days(from)?)
}

/// Calendar date to days since 1970-01-01 (the inverse of `civil_from_days`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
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
    #[test]
    fn days_between_counts_calendar_days() {
        use super::days_between;
        assert_eq!(days_between("2027-01-01", "2027-01-01"), Some(0));
        assert_eq!(days_between("2027-01-01", "2027-01-31"), Some(30));
        assert_eq!(days_between("2027-01-01", "2028-01-01"), Some(365));
        assert_eq!(days_between("2028-01-01", "2029-01-01"), Some(366));
        assert_eq!(days_between("2027-03-01", "2027-02-01"), Some(-28));
        assert_eq!(days_between("2027-02-30", "2027-03-01"), None);
        assert_eq!(days_between("soon", "2027-03-01"), None);
    }

    use super::*;

    fn at(secs: u64, micros: u32) -> SystemTime {
        UNIX_EPOCH + Duration::new(secs, micros * 1000)
    }

    #[test]
    fn parses_what_it_formats_and_offsets() {
        for secs in [0, 1, 86_399, 951_782_400, 1_800_000_000, 4_102_444_800] {
            for micros in [0, 1, 123_456, 999_999] {
                let t = at(secs, micros);
                assert_eq!(parse_rfc3339(&rfc3339(t)), Some(t), "{secs} {micros}");
            }
        }
        assert_eq!(
            parse_rfc3339("2027-01-16T09:30:00Z"),
            Some(at(1_800_091_800, 0))
        );
        assert_eq!(
            parse_rfc3339("2027-01-16T10:30:00+01:00"),
            Some(at(1_800_091_800, 0))
        );
        assert_eq!(
            parse_rfc3339("2027-01-16T04:30:00-05:00"),
            Some(at(1_800_091_800, 0))
        );
        assert_eq!(
            parse_rfc3339("2027-01-16T09:30:00.5Z"),
            Some(at(1_800_091_800, 500_000))
        );
    }

    #[test]
    fn rejects_what_is_not_rfc3339() {
        for bad in [
            "",
            "2027-01-16",
            "2027-01-16T09:30:00",
            "2027-01-16 09:30:00Z",
            "2027-02-30T00:00:00Z",
            "2027-01-16T24:00:00Z",
            "2027-01-16T09:60:00Z",
            "2027-01-16T09:30:00.Z",
            "2027-01-16T09:30:00.1234567Z",
            "2027-01-16T09:30:00+0100",
            "2027-01-16T09:30:00+24:00",
            "1969-12-31T23:59:59Z",
            "2027-01-16T09:30:00Zjunk",
        ] {
            assert_eq!(parse_rfc3339(bad), None, "{bad}");
        }
    }

    /// #259: the offset must not carry a time out of the years the contract can write.
    #[test]
    fn rejects_a_time_outside_the_years_0000_to_9999_in_utc() {
        assert_eq!(parse_rfc3339("9999-12-31T23:59:59-10:00"), None);
        assert_eq!(parse_rfc3339("9999-12-31T23:59:59-00:01"), None);
        assert_eq!(parse_rfc3339("0000-01-01T00:00:00+10:00"), None);
        let last = parse_rfc3339("9999-12-31T23:59:59.999999Z");
        assert_eq!(
            last.map(rfc3339).as_deref(),
            Some("9999-12-31T23:59:59.999999Z")
        );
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
