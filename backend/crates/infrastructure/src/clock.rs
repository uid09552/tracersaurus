//! The operating system's clock as the `Clock` port.

use std::time::SystemTime;

use tracersaurus_application::ports::Clock;

/// Reads the operating system's wall clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> SystemTime {
        SystemTime::now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_clock_reads_the_wall_clock() {
        let before = SystemTime::now();
        let read = SystemClock.now();
        let after = SystemTime::now();
        assert!(
            before <= read && read <= after,
            "{read:?} not within the call"
        );
    }
}
