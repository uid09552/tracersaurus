//! Version order (glossary section 3, REQ-VER-002 and REQ-VER-003).
//!
//! The order is also stored as a text key (`sort_key`), so the database can sort
//! and page by it with a plain byte comparison. The key has the same order as
//! the comparison functions; a test checks that for many pairs.
//!
//! Key layout, for a parseable version: `A`, then for each core part `P`, the
//! length of its digits (3 digits) and its digits without leading zeros (parts
//! that are 0 at the end are dropped, so `1.2` and `1.2.0` are equal), then `!`;
//! then `~` without a pre-release, else `-` and per identifier `N` + length +
//! digits (numeric) or `S` + bytes + `!` (other), and a final `!`; then `#` and
//! the original string, which is the tie-break of the total order (step 6).
//! A shorter list is a prefix, and `!` and `#` sort below every other marker, so
//! it comes first. An unparseable version is `B#` and the original string.

use std::cmp::Ordering;

/// The stored form of a version's position in the order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortKey {
    /// False for versions that do not parse; they sort after the others in both directions.
    pub parseable: bool,
    pub key: String,
}

fn number(digits: &str) -> String {
    let trimmed = digits.trim_start_matches('0');
    let trimmed = if trimmed.is_empty() { "0" } else { trimmed };
    format!("{:03}{trimmed}", trimmed.len())
}

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The order part of the key of a parseable version, or `None`.
fn order_part(version: &str) -> Option<String> {
    // 1. A `v` or `V` followed by a digit is dropped.
    let rest = match version.as_bytes() {
        [b'v' | b'V', d, ..] if d.is_ascii_digit() => &version[1..],
        _ => version,
    };
    // 2. Build metadata is ignored and never validated.
    let rest = rest.split_once('+').map_or(rest, |(head, _)| head);
    // 3. Pre-release after the first `-`.
    let (core, pre) = match rest.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (rest, None),
    };
    // 4. The core is numbers separated by dots.
    let mut parts: Vec<&str> = core.split('.').collect();
    if !parts.iter().all(|p| all_digits(p)) {
        return None;
    }
    while parts.last().is_some_and(|p| p.bytes().all(|b| b == b'0')) {
        parts.pop();
    }
    let mut key = String::from("A");
    for part in parts {
        key.push('P');
        key.push_str(&number(part));
    }
    key.push('!');
    match pre {
        None => key.push('~'),
        Some(pre) => {
            key.push('-');
            for identifier in pre.split('.') {
                if identifier.is_empty() {
                    return None;
                }
                if all_digits(identifier) {
                    key.push('N');
                    key.push_str(&number(identifier));
                } else {
                    key.push('S');
                    key.push_str(identifier);
                    key.push('!');
                }
            }
            key.push('!');
        }
    }
    Some(key)
}

/// The key to store for `version`.
pub fn sort_key(version: &str) -> SortKey {
    match order_part(version) {
        Some(mut key) => {
            key.push('#');
            key.push_str(version);
            SortKey {
                parseable: true,
                key,
            }
        }
        None => SortKey {
            parseable: false,
            key: format!("B#{version}"),
        },
    }
}

/// Version order, steps 1 to 5: `1.2` equals `1.2.0`.
pub fn compare_order(a: &str, b: &str) -> Ordering {
    match (order_part(a), order_part(b)) {
        (Some(x), Some(y)) => x.cmp(&y),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => a.as_bytes().cmp(b.as_bytes()),
    }
}

/// Total order: version order, then the original strings in byte order (step 6).
pub fn compare_total(a: &str, b: &str) -> Ordering {
    compare_order(a, b).then_with(|| a.as_bytes().cmp(b.as_bytes()))
}

/// Sorts as the API does: parseable versions first, unparseable last, in both directions.
pub fn sort_versions<T: AsRef<str>>(versions: &mut [T], descending: bool) {
    let class = |v: &T| !sort_key(v.as_ref()).parseable;
    versions.sort_by(|a, b| {
        let by_order = compare_total(a.as_ref(), b.as_ref());
        class(a).cmp(&class(b)).then(if descending {
            by_order.reverse()
        } else {
            by_order
        })
    });
}

/// The first version in `-version` order (REQ-VER-003), if any.
pub fn latest_version<'a>(versions: &[&'a str]) -> Option<&'a str> {
    versions.iter().copied().max_by(|a, b| {
        let (ka, kb) = (sort_key(a), sort_key(b));
        (ka.parseable, &ka.key).cmp(&(kb.parseable, &kb.key))
    })
}

#[cfg(test)]
#[path = "version_order_tests.rs"]
mod tests;
