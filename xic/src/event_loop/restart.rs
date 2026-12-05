//! When to start a program again that ended: at once is never, but a first
//! end is made good almost at once; the waits grow while it keeps ending soon,
//! and after too many it is left alone. Pure.

use std::time::Duration;

/// The wait before the first new start: short, as what it showed (a bar, a
/// wallpaper, a locker) is missing meanwhile.
const FIRST: Duration = Duration::from_millis(100);
/// The wait after the next end that follows soon, doubled for each one after
/// that, up to the most.
const AGAIN: Duration = Duration::from_secs(1);
const MOST: Duration = Duration::from_secs(30);
/// Running this long, it ended for a reason of its own: waits start over.
const SETTLED: Duration = Duration::from_secs(60);
/// So many ends at once in a row, and it is left alone.
const GIVE_UP: u32 = 8;

#[derive(Debug, Default)]
pub(super) struct Restart {
    quick: u32,
    started: Duration,
    /// When to start again, while waiting to.
    pub next: Option<Duration>,
}

impl Restart {
    pub fn started(&mut self, now: Duration) {
        (self.started, self.next) = (now, None);
    }

    /// It ended, or could not be started: when to try again, if ever.
    pub fn ended(&mut self, now: Duration) -> Option<Duration> {
        if now.saturating_sub(self.started) >= SETTLED {
            self.quick = 0;
        }
        self.quick += 1;
        let wait = match self.quick {
            1 => FIRST,
            quick => AGAIN.saturating_mul(1 << (quick - 2).min(16)).min(MOST),
        };
        self.next = (self.quick <= GIVE_UP).then(|| now + wait);
        self.next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn accepts_new_starts_after_longer_and_longer_waits_up_to_the_most() {
        let mut restart = Restart::default();
        let mut now = Duration::ZERO;
        let waits: Vec<u128> = (0..GIVE_UP)
            .map(|_| {
                restart.started(now);
                let next = restart.ended(now).expect("another start");
                let wait = (next - now).as_millis();
                now = next;
                wait
            })
            .collect();
        assert_eq!(waits, [100, 1000, 2000, 4000, 8000, 16000, 30000, 30000]);
    }

    #[test]
    fn rejects_a_start_after_too_many_quick_ends_and_forgets_them_after_a_long_run() {
        let mut restart = Restart::default();
        for _ in 0..GIVE_UP {
            restart.started(Duration::ZERO);
            restart.ended(Duration::ZERO);
        }
        restart.started(Duration::ZERO);
        assert_eq!(restart.ended(secs(59)), None);
        restart.started(secs(100));
        let soon = Duration::from_millis(100);
        assert_eq!(restart.ended(secs(160)), Some(secs(160) + soon));
    }
}
