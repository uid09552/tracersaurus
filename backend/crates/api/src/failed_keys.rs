//! Failed API key attempts are limited per source address, and per source and
//! key id (design section 5, REQ-KEY-005). Counting per key id alone would let
//! anyone who knows a key's public id lock the pipeline out; counting per
//! source keeps that to the attacker's own address. In memory, per instance.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::Mutex,
    time::{Duration, Instant},
};

const WINDOW: Duration = Duration::from_secs(60);
/// Failures per source address and window.
const PER_SOURCE: u32 = 30;
/// Failures per source address and key id and window.
const PER_SOURCE_AND_KEY: u32 = 10;
/// Entries kept; past this the table is cleaned, then reset, so memory stays bounded.
const MAX_ENTRIES: usize = 10_000;

struct Window {
    count: u32,
    started: Instant,
}

type Counters = HashMap<(IpAddr, Option<String>), Window>;

#[derive(Default)]
pub struct FailedKeys {
    counters: Mutex<Counters>,
}

impl FailedKeys {
    /// Seconds to wait if this source (or this source and key) is over its limit.
    pub fn retry_after(&self, source: IpAddr, id: Option<&str>, now: Instant) -> Option<u64> {
        let counters = self
            .counters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        [
            ((source, None), PER_SOURCE),
            ((source, id.map(str::to_owned)), PER_SOURCE_AND_KEY),
        ]
        .into_iter()
        .filter_map(|(key, limit)| {
            let window = counters.get(&key)?;
            let age = now.saturating_duration_since(window.started);
            (age < WINDOW && window.count >= limit).then(|| (WINDOW - age).as_secs().max(1))
        })
        .max()
    }

    pub fn record(&self, source: IpAddr, id: Option<&str>, now: Instant) {
        let mut counters = self
            .counters
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if counters.len() >= MAX_ENTRIES {
            counters.retain(|_, w| now.saturating_duration_since(w.started) < WINDOW);
            if counters.len() >= MAX_ENTRIES {
                counters.clear();
            }
        }
        for key in [(source, None), (source, id.map(str::to_owned))] {
            let window = counters.entry(key).or_insert(Window {
                count: 0,
                started: now,
            });
            if now.saturating_duration_since(window.started) >= WINDOW {
                *window = Window {
                    count: 0,
                    started: now,
                };
            }
            window.count += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    fn ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, last))
    }

    #[test]
    fn ten_failures_for_one_key_block_that_source_and_key_only() {
        let limits = FailedKeys::default();
        let now = Instant::now();
        for _ in 0..10 {
            assert!(limits.retry_after(ip(1), Some("abc"), now).is_none());
            limits.record(ip(1), Some("abc"), now);
        }
        assert!(limits.retry_after(ip(1), Some("abc"), now).is_some());
        // the same key from another address, and another key from this one, are not blocked
        assert!(limits.retry_after(ip(2), Some("abc"), now).is_none());
        assert!(limits.retry_after(ip(1), Some("other"), now).is_none());
    }

    #[test]
    fn thirty_failures_from_a_source_block_it_for_every_key() {
        let limits = FailedKeys::default();
        let now = Instant::now();
        for n in 0..30 {
            limits.record(ip(1), Some(&format!("key{n}")), now);
        }
        assert!(limits.retry_after(ip(1), Some("fresh"), now).is_some());
        assert!(limits.retry_after(ip(2), Some("fresh"), now).is_none());
    }

    #[test]
    fn the_block_ends_with_the_window() {
        let limits = FailedKeys::default();
        let now = Instant::now();
        for _ in 0..10 {
            limits.record(ip(1), Some("abc"), now);
        }
        let wait = limits.retry_after(ip(1), Some("abc"), now);
        assert!(wait.is_some_and(|s| (1..=60).contains(&s)));
        assert!(
            limits
                .retry_after(ip(1), Some("abc"), now + Duration::from_secs(61))
                .is_none()
        );
    }
}
