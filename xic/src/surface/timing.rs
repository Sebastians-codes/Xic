//! The time constraint of `commit-timing-v1`: when a commit meant to be shown
//! no earlier than some time may take effect. Pure.

use std::time::Duration;

/// A refresh this close before the target counts as at it, so a picture can
/// be shown that much early: clients aim at a predicted refresh, and what
/// they compute and what the display says differ by a little. Without this,
/// rounding would cost them a whole refresh.
const TOLERANCE: Duration = Duration::from_micros(250);

/// When a commit with `target` may take effect, so that the first picture
/// holding it is shown at the first refresh at or after the target: once the
/// refresh before that one has passed. `display` is the latest refresh's time
/// and the nanoseconds between two; without it the target itself has to do.
pub fn release_at(target: Duration, display: Option<(Duration, u32)>) -> Duration {
    let Some((last, refresh)) = display.filter(|d| d.1 > 0) else {
        return target;
    };
    let Some(ahead) = target.checked_sub(last + TOLERANCE) else {
        // Reached already: the next refresh is at or after it.
        return Duration::ZERO;
    };
    let refresh = u128::from(refresh);
    // The first refresh at or after the target, counted from `last`.
    let count = ahead.as_nanos().div_ceil(refresh).max(1);
    // An eighth into the refresh before it: that one has surely latched, and
    // most of the time until ours is left.
    let nanoseconds = (count - 1) * refresh + refresh / 8;
    last + Duration::from_nanos(u64::try_from(nanoseconds).unwrap_or(u64::MAX))
}

/// How many pictures' showings are remembered.
const REMEMBERED: usize = 8;

/// How long after being made the display shows our pictures, in whole
/// refreshes beyond the next one: a host may need one more than a client of
/// its own would.
#[derive(Clone, Debug, Default)]
pub struct Latency {
    /// The latest pictures made: their number and when.
    made: [(u32, Duration); REMEMBERED],
    /// What the latest ones shown took.
    took: [Option<u32>; REMEMBERED],
    next: usize,
}

impl Latency {
    pub fn made(&mut self, picture: u32, at: Duration) {
        self.made[picture as usize % REMEMBERED] = (picture, at);
    }

    pub fn shown(&mut self, picture: u32, at: Duration, refresh: u32) {
        let (number, made) = self.made[picture as usize % REMEMBERED];
        if number != picture || refresh == 0 {
            return;
        }
        // Made at a refresh and shown at the next is no refresh beyond it.
        let after = at.saturating_sub(made).as_nanos().saturating_sub(1);
        let beyond = after / u128::from(refresh);
        self.took[self.next % REMEMBERED] = Some(u32::try_from(beyond).unwrap_or(u32::MAX));
        self.next = self.next.wrapping_add(1);
    }

    /// The least the latest pictures took: one held up for some other reason
    /// says nothing of the next. Never more than a few, so that a mistaken
    /// measure cannot let pictures go far ahead of their time.
    pub fn refreshes(&self) -> u32 {
        let least = self.took.iter().flatten().min().copied();
        least.unwrap_or(0).min(3)
    }
}

/// [`release_at`] for a display that shows a picture `late` refreshes after
/// the next one.
pub fn release_for(target: Duration, display: Option<(Duration, u32)>, late: u32) -> Duration {
    let refresh = display.map_or(0, |d| d.1);
    let ahead = Duration::from_nanos(u64::from(refresh) * u64::from(late));
    release_at(target.saturating_sub(ahead), display)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFRESH: u32 = 8_000_000;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    fn at(target: Duration) -> Duration {
        release_at(target, Some((ms(80), REFRESH)))
    }

    #[test]
    fn accepts_a_commit_after_the_refresh_before_its_target() {
        // Refreshes at 88, 96, 104: a target of 100 is shown at 104.
        assert_eq!(at(ms(100)), ms(97));
        assert_eq!(at(ms(104)), ms(97));
        // A hair late counts as on time.
        assert_eq!(at(Duration::from_micros(104_200)), ms(97));
        // The very next refresh, or one already reached.
        assert_eq!(at(ms(85)), ms(81));
        assert_eq!(at(ms(60)), Duration::ZERO);
    }

    #[test]
    fn rejects_taking_effect_in_time_for_an_earlier_refresh() {
        for target in 81..200 {
            let released = at(ms(target));
            // The first refresh after the release is not before the target.
            let next = (released.saturating_sub(ms(80)).as_millis() / 8 + 1) * 8 + 80;
            assert!(next >= u128::from(target), "{target}: {released:?}");
        }
    }

    #[test]
    fn a_display_that_shows_late_is_given_commits_that_much_earlier() {
        let display = Some((ms(80), REFRESH));
        assert_eq!(release_for(ms(104), display, 0), ms(97));
        assert_eq!(release_for(ms(104), display, 1), ms(89));
    }

    #[test]
    fn accepts_the_least_latency_of_the_latest_pictures_shown() {
        let mut latency = Latency::default();
        assert_eq!(latency.refreshes(), 0);
        // Made 1 ms after a refresh, shown at the second one after.
        latency.made(1, ms(81));
        latency.shown(1, ms(96), REFRESH);
        assert_eq!(latency.refreshes(), 1);
        // Made at one and shown at the next.
        latency.made(2, ms(96));
        latency.shown(2, ms(104), REFRESH);
        assert_eq!(latency.refreshes(), 0);
    }

    #[test]
    fn rejects_unknown_pictures_unknown_refreshes_and_absurd_latencies() {
        let mut latency = Latency::default();
        latency.shown(5, ms(900), REFRESH);
        latency.made(1, ms(80));
        latency.shown(1, ms(900), 0);
        assert_eq!(latency.refreshes(), 0);
        latency.shown(1, ms(900), REFRESH);
        assert_eq!(latency.refreshes(), 3);
    }

    #[test]
    fn without_a_known_refresh_the_target_itself_is_waited_for() {
        assert_eq!(release_at(ms(100), None), ms(100));
        assert_eq!(release_at(ms(100), Some((ms(80), 0))), ms(100));
    }
}
