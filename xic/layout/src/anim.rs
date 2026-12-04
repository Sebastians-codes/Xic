//! A critically damped spring (damping ratio 1), evaluated exactly at whatever
//! time is asked: no step size, no clock of its own.

use std::time::Duration;

/// Closer to the target than this, and barely moving, is there.
const NEAR: f64 = 0.5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spring {
    pub target: f64,
    /// Distance from the target and speed at `start`.
    distance: f64,
    velocity: f64,
    start: Duration,
    /// The natural frequency, per second.
    omega: f64,
}

impl Spring {
    pub fn new(from: f64, velocity: f64, target: f64, stiffness: f64, now: Duration) -> Self {
        Spring {
            target,
            distance: from - target,
            velocity,
            start: now,
            omega: stiffness.sqrt(),
        }
    }

    /// Position and velocity at `now`; `None` once settled. It never passes the
    /// target: a speed that would carry it across ends the motion there.
    pub fn sample(&self, now: Duration) -> Option<(f64, f64)> {
        let t = now.saturating_sub(self.start).as_secs_f64();
        let decay = (-self.omega * t).exp();
        let pull = self.velocity + self.omega * self.distance;
        let distance = (self.distance + pull * t) * decay;
        let velocity = (self.velocity - self.omega * pull * t) * decay;
        let crossed = distance * self.distance < 0.0;
        let rests = distance.abs() < NEAR && velocity.abs() < NEAR * self.omega;
        (!crossed && !rests).then_some((self.target + distance, velocity))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(spring: &Spring, ms: u64) -> Option<(f64, f64)> {
        spring.sample(Duration::from_millis(ms))
    }

    fn spring(from: f64, velocity: f64) -> Spring {
        Spring::new(from, velocity, 0.0, 2500.0, Duration::ZERO)
    }

    #[test]
    fn starts_where_and_how_fast_it_was() {
        assert_eq!(at(&spring(100.0, -30.0), 0), Some((100.0, -30.0)));
    }

    #[test]
    fn at_the_target_and_still_is_settled() {
        assert_eq!(at(&spring(0.0, 0.0), 0), None);
    }

    #[test]
    fn a_screen_width_settles_within_a_third_of_a_second() {
        let far = spring(2560.0, 0.0);
        assert!(at(&far, 100).is_some());
        assert_eq!(at(&far, 330), None);
    }

    #[test]
    fn never_crosses_the_target_even_when_thrown_at_it() {
        let thrown = spring(10.0, -100_000.0);
        assert!(
            (0..500)
                .filter_map(|ms| at(&thrown, ms))
                .all(|s| s.0 >= 0.0)
        );
    }

    #[test]
    fn thrown_away_it_turns_round() {
        let away = spring(10.0, 5000.0);
        assert!(at(&away, 10).is_some_and(|s| s.0 > 10.0));
        assert_eq!(at(&away, 1000), None);
    }

    #[test]
    fn sampling_on_the_way_changes_nothing() {
        let whole = spring(500.0, 0.0);
        let (from, velocity) = at(&whole, 20).unwrap();
        let rest = Spring::new(from, velocity, 0.0, 2500.0, Duration::from_millis(20));
        let (a, b) = (at(&whole, 50).unwrap().0, at(&rest, 50).unwrap().0);
        assert!((a - b).abs() < 1e-6, "{a} {b}");
    }
}
