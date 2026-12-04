//! Where a backend's time comes from: the system's monotonic clock, or one
//! that moves only when told, so tests are deterministic.

use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum Clock {
    Real(Instant),
    Manual(Duration),
}

impl Default for Clock {
    fn default() -> Self {
        Self::manual()
    }
}

impl Clock {
    pub fn real() -> Self {
        Clock::Real(Instant::now())
    }

    pub fn manual() -> Self {
        Clock::Manual(Duration::ZERO)
    }

    /// Time since the clock started.
    pub fn now(&self) -> Duration {
        match self {
            Clock::Real(started) => started.elapsed(),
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
        clock.advance(Duration::from_secs(3600));
        assert!(clock.now() < Duration::from_secs(60));
    }
}
