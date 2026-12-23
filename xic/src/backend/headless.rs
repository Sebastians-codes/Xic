//! The backend without GPU or screen. Its clock moves only when told to, so
//! everything that depends on time is deterministic.

use std::time::Duration;

use super::clock::Clock;

#[derive(Debug, Default)]
pub struct Headless {
    clock: Clock,
}

impl Headless {
    /// On the system's clock instead: between two readings of it time passes,
    /// which the other one hides.
    pub fn on_real_time() -> Self {
        Headless {
            clock: Clock::real(),
        }
    }

    /// Time since the backend started.
    pub fn now(&self) -> Duration {
        self.clock.now()
    }

    /// Moves the clock and returns the new time.
    pub fn advance(&mut self, by: Duration) -> Duration {
        self.clock.advance(by);
        self.clock.now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_moves_only_when_advanced() {
        let mut backend = Headless::default();
        assert_eq!(backend.now(), Duration::ZERO);
        backend.advance(Duration::from_millis(6));
        let now = backend.advance(Duration::from_millis(1));
        assert_eq!((now, backend.now()), (now, Duration::from_millis(7)));
    }
}
