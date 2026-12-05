//! What each monitor's display says of its refreshes, and how long it takes
//! to show our pictures: a commit waiting for its time is let go by the clock
//! of the monitor its surface is on. Pure.

use std::time::Duration;

use crate::surface::timing::{self, Latency};

#[derive(Debug)]
struct Clock {
    /// Its registry name; 0 while there is one monitor, which nothing tells
    /// apart.
    monitor: u32,
    /// The latest refresh it showed a picture at, and the nanoseconds between
    /// two; 0 for those if there is no next one to aim at.
    display: Option<(Duration, u32)>,
    /// How long after being made it shows them. Pictures' numbers are its
    /// own.
    latency: Latency,
}

#[derive(Debug, Default)]
pub struct Clocks {
    list: Vec<Clock>,
}

impl Clocks {
    fn of(&mut self, monitor: u32) -> &mut Clock {
        // One monitor named 0 and several by their names never both hold:
        // what was heard the other way is stale.
        self.list.retain(|c| (c.monitor == 0) == (monitor == 0));
        let at = match self.list.iter().position(|c| c.monitor == monitor) {
            Some(at) => at,
            None => {
                self.list.push(Clock {
                    monitor,
                    display: None,
                    latency: Latency::default(),
                });
                self.list.len() - 1
            }
        };
        &mut self.list[at]
    }

    /// Picture `picture` of `monitor` was made `at`.
    pub fn made(&mut self, monitor: u32, picture: u32, at: Duration) {
        self.of(monitor).latency.made(picture, at);
    }

    /// Picture `picture` of `monitor` was shown `at`, refreshes `refresh`
    /// nanoseconds apart; `apart` is that, or 0 where none follows to aim at.
    pub fn shown(&mut self, monitor: u32, picture: u32, at: Duration, refresh: u32, apart: u32) {
        let clock = self.of(monitor);
        clock.display = Some((at, apart));
        clock.latency.shown(picture, at, refresh);
    }

    /// Forgets the monitors that are not among `keep`.
    pub fn retain(&mut self, keep: impl Fn(u32) -> bool) {
        self.list.retain(|c| c.monitor == 0 || keep(c.monitor));
    }

    /// When a commit not to be shown before `target`, of a surface on
    /// `monitor`, may take effect. A monitor not heard of yet has no
    /// refreshes: the target itself has to do. A surface on none in
    /// particular goes by the first heard of.
    pub fn release_at(&self, monitor: u32, target: Duration) -> Duration {
        let own = self.list.iter().find(|c| c.monitor == monitor);
        let only = self.list.iter().find(|c| c.monitor == 0);
        let any = self.list.first().filter(|_| monitor == 0);
        match own.or(only).or(any) {
            Some(clock) => timing::release_for(target, clock.display, clock.latency.refreshes()),
            None => timing::release_for(target, None, 0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    /// A panel refreshing every 6 ms beside a screen every 16 ms.
    fn two() -> Clocks {
        let mut clocks = Clocks::default();
        clocks.shown(1000, 1, ms(120), 6_000_000, 6_000_000);
        clocks.shown(1001, 1, ms(128), 16_000_000, 16_000_000);
        clocks
    }

    #[test]
    fn accepts_each_surface_going_by_its_own_monitors_refreshes() {
        let clocks = two();
        // 140: the panel refreshes at 144, the screen at 144 too, but each is
        // let go an eighth into its own refresh before that.
        assert_eq!(
            clocks.release_at(1000, ms(140)),
            Duration::from_micros(138_750)
        );
        assert_eq!(clocks.release_at(1001, ms(140)), ms(130));
    }

    #[test]
    fn rejects_the_latest_refresh_of_another_monitor() {
        let mut clocks = two();
        clocks.shown(1000, 2, ms(1000), 6_000_000, 6_000_000);
        assert_eq!(clocks.release_at(1001, ms(140)), ms(130), "unmoved");
        // One not heard of has no refreshes.
        assert_eq!(clocks.release_at(1002, ms(140)), ms(140));
    }

    #[test]
    fn a_rate_that_varies_has_nothing_to_aim_at() {
        let mut clocks = Clocks::default();
        clocks.shown(0, 1, ms(120), 6_000_000, 0);
        assert_eq!(clocks.release_at(1000, ms(140)), ms(140));
    }

    #[test]
    fn what_was_heard_while_there_was_one_monitor_goes_with_it() {
        let mut clocks = Clocks::default();
        clocks.shown(0, 1, ms(120), 6_000_000, 6_000_000);
        assert_ne!(clocks.release_at(1001, ms(140)), ms(140));
        clocks.shown(1000, 1, ms(128), 6_000_000, 6_000_000);
        assert_eq!(clocks.release_at(1001, ms(140)), ms(140));
        clocks.retain(|_| false);
        assert_eq!(clocks.release_at(1000, ms(140)), ms(140));
    }
}
