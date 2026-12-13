//! Ports: what use cases need from the outside world, as traits that
//! infrastructure implements.

use std::time::SystemTime;

/// The current time. Use cases read time only through this port, so tests and
/// the golden dataset can fix it (`recordedAt`, the default `actualAt`, "late").
pub trait Clock: Send + Sync {
    /// The current instant (UTC; `SystemTime` carries no time zone).
    fn now(&self) -> SystemTime;
}

/// A clock that always returns the same instant, for tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FixedClock(pub SystemTime);

impl Clock for FixedClock {
    fn now(&self) -> SystemTime {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn fixed_clock_returns_its_instant() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        let clock = FixedClock(at);
        assert_eq!(clock.now(), at);
        assert_eq!(clock.now(), at);
    }

    #[test]
    fn clock_is_usable_as_a_trait_object() {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(42);
        let clock: Box<dyn Clock> = Box::new(FixedClock(at));
        assert_eq!(clock.now(), at);
    }
}
