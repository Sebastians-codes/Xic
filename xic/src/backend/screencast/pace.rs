//! When the next picture is to be asked for, so that a viewer gets as many a
//! second as it wants and xic captures no more than that. Pure.

use std::time::Duration;

#[derive(Debug, Default)]
pub struct Pace {
    /// Between two pictures; zero for as many as the monitor shows.
    step: Duration,
    due: Duration,
}

impl Pace {
    /// `rate` is the most pictures a second the viewer wants, `refresh` how
    /// many the monitor shows in a thousand seconds.
    pub fn new(rate: Option<(u32, u32)>, refresh: i32) -> Self {
        let refresh = f64::from(refresh) / 1000.0;
        let wanted = rate.filter(|&(num, of)| num > 0 && of > 0);
        let wanted = wanted.map(|(num, of)| f64::from(num) / f64::from(of));
        // One close to the monitor's is the monitor's: a grid of our own
        // beside it would only skip a refresh now and then.
        let limited = wanted.filter(|w| *w < refresh * 0.99);
        Pace {
            step: limited.map_or(Duration::ZERO, |w| Duration::from_secs_f64(1.0 / w)),
            due: Duration::ZERO,
        }
    }

    /// When one may be asked for.
    pub fn due(&self) -> Duration {
        self.due
    }

    /// One is asked for. The next is due a step after this one was, so that
    /// lateness does not add up, unless this one is late by more than that.
    pub fn asked(&mut self, now: Duration) {
        let from = match now.saturating_sub(self.due) > self.step {
            true => now,
            false => self.due,
        };
        self.due = from + self.step;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn us(us: u64) -> Duration {
        Duration::from_micros(us)
    }

    /// How many are asked for in a second when asked `late` after each is due.
    fn in_a_second(mut pace: Pace, late: Duration) -> usize {
        let start = us(5_000_000);
        let mut now = start;
        let mut asked = 0;
        while now < start + us(1_000_000) {
            pace.asked(now);
            asked += 1;
            now = pace.due().max(now + us(6060)) + late;
        }
        asked
    }

    #[test]
    fn a_viewer_gets_the_rate_it_wants_though_each_is_a_little_late() {
        for late in [0, 900, 6000] {
            let asked = in_a_second(Pace::new(Some((60, 1)), 165_000), us(late));
            assert!((59..=61).contains(&asked), "{asked} when {late} us late");
        }
    }

    #[test]
    fn a_rate_at_or_past_the_monitor_s_or_none_is_no_limit() {
        for rate in [
            None,
            Some((60, 1)),
            Some((144, 1)),
            Some((0, 1)),
            Some((1, 0)),
        ] {
            let mut pace = Pace::new(rate, 59_950);
            pace.asked(us(10_000_000));
            assert_eq!(pace.due(), us(10_000_000), "{rate:?}");
        }
    }

    #[test]
    fn a_monitor_that_stood_still_is_not_caught_up_on() {
        let mut pace = Pace::new(Some((50, 1)), 165_000);
        pace.asked(us(1_000_000));
        pace.asked(us(9_000_000));
        assert_eq!(pace.due(), us(9_020_000));
    }
}
