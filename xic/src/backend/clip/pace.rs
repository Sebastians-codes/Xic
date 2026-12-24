//! When the next picture is due. Pure.

use std::time::Duration;

/// Pictures at even times; those that could not be begun in time are left
/// out rather than made up for.
#[derive(Debug)]
pub struct Pace {
    every: Duration,
    next: Duration,
}

impl Pace {
    pub fn new(rate: u32, now: Duration) -> Self {
        Pace {
            every: Duration::from_secs(1) / rate.max(1),
            next: now,
        }
    }

    /// How long until the next is due; none if it is.
    pub fn wait(&self, now: Duration) -> Option<Duration> {
        self.next.checked_sub(now).filter(|w| !w.is_zero())
    }

    /// The one due is begun.
    pub fn begun(&mut self, now: Duration) {
        self.next += self.every;
        if self.next <= now {
            self.next = now + self.every;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn pictures_begun_a_little_late_do_not_push_the_next_ones_back() {
        let mut pace = Pace::new(100, MS(0));
        assert_eq!(pace.wait(MS(0)), None);
        pace.begun(MS(4));
        assert_eq!(pace.wait(MS(4)), Some(MS(6)));
        assert_eq!(pace.wait(MS(10)), None);
    }

    #[test]
    fn those_missed_are_not_made_up_for() {
        let mut pace = Pace::new(100, MS(0));
        pace.begun(MS(500));
        assert_eq!(pace.wait(MS(500)), Some(MS(10)));
    }
}
