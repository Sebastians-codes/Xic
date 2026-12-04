//! Where a backend's time comes from: the system's monotonic clock, or one
//! that moves only when told, so tests are deterministic.

use std::time::Duration;

use super::cpu_time;

#[derive(Debug)]
pub enum Clock {
    Real,
    Manual(Duration),
}

impl Default for Clock {
    fn default() -> Self {
        Self::manual()
    }
}

impl Clock {
    pub fn real() -> Self {
        Clock::Real
    }

    pub fn manual() -> Self {
        Clock::Manual(Duration::ZERO)
    }

    /// A reading of `CLOCK_MONOTONIC`, which clients are told times as; a
    /// manual clock starts at zero.
    pub fn now(&self) -> Duration {
        match self {
            Clock::Real => cpu_time::monotonic(),
            Clock::Manual(now) => *now,
        }
    }

    /// Moves a manual clock; a real one cannot be pushed.
    pub fn advance(&mut self, by: Duration) {
        if let Clock::Manual(now) = self {
            *now = now.saturating_add(by);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manual_clock_moves_only_when_advanced() {
        let mut clock = Clock::manual();
        assert_eq!(clock.now(), Duration::ZERO);
        clock.advance(Duration::from_millis(6));
        assert_eq!(clock.now(), Duration::from_millis(6));
    }

    #[test]
    fn a_real_clock_ignores_pushing() {
        let mut clock = Clock::real();
        let before = clock.now();
        clock.advance(Duration::from_secs(3600));
        assert!(clock.now() - before < Duration::from_secs(60));
    }

    /// Clients are told times as readings of `CLOCK_MONOTONIC`.
    #[test]
    fn a_real_clock_reads_the_systems_monotonic_clock() {
        let system = cpu_time::monotonic();
        let ours = Clock::real().now();
        assert!(
            ours.abs_diff(system) < Duration::from_secs(1),
            "{ours:?} {system:?}"
        );
    }
}
