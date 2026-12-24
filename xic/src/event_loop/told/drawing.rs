//! What of a refresh is kept for making its picture: what the kernel wants to
//! flip in, and what the pictures before took to draw. A display that shows
//! pictures late all the same has more kept for a while. Pure.

use std::time::Duration;

use wire::proto::wp_presentation_feedback::kind;

use super::FLIP;
use crate::server::Shown;

/// What is kept until enough was drawn to go by, or a third of the refresh
/// where that is more; and the most that is kept for drawing.
const UNKNOWN: Duration = Duration::from_millis(4);

/// That is so many pictures.
const ENOUGH: u32 = 30;

/// Over about how many pictures a slow one is forgotten.
const OVER: u32 = 64;

/// Refreshes missed no further apart than this say that more has to be kept;
/// one alone may be anything.
const AGAIN: Duration = Duration::from_secs(5);

/// How long none may be missed before less is tried again.
const CALM: Duration = Duration::from_secs(60);

/// A refresh is told from the last one only so long.
const FOLLOWED: Duration = Duration::from_millis(100);

/// One monitor's.
#[derive(Debug, Default)]
struct Display {
    number: u32,
    /// The last refresh that showed a picture, and the time to the next.
    refresh: Option<(Duration, Duration)>,
    /// A picture made with as much time left as is kept, and the refresh it
    /// is to be shown at.
    meant: Option<(u32, Duration)>,
    missed: Option<Duration>,
    /// Kept beyond what drawing takes.
    more: Duration,
}

#[derive(Debug, Default)]
pub(super) struct Drawing {
    /// The longest a picture took, a little less with every quicker one.
    took: Duration,
    seen: u32,
    displays: Vec<Display>,
}

impl Drawing {
    fn on(&mut self, number: u32) -> &mut Display {
        let found = self.displays.iter().position(|d| d.number == number);
        let at = found.unwrap_or_else(|| {
            self.displays.push(Display {
                number,
                ..Display::default()
            });
            self.displays.len() - 1
        });
        &mut self.displays[at]
    }

    /// Making a picture took `took`, on the CPU and the GPU together.
    pub(super) fn learn(&mut self, took: Duration) {
        self.seen = self.seen.saturating_add(1);
        self.took = took.max(self.took - self.took.saturating_sub(took) / OVER);
    }

    /// What of each refresh of monitor `number`, `period` long, is kept.
    pub(super) fn kept(&mut self, number: u32, period: Duration) -> Duration {
        let most = (period / 3).max(UNKNOWN);
        let known = FLIP + self.took * 5 / 4;
        let drawing = if self.seen < ENOUGH { most } else { known };
        drawing.min(most) + self.on(number).more
    }

    /// Picture `picture` of monitor `number` was made at `now`.
    pub(super) fn made(&mut self, number: u32, picture: u32, now: Duration) {
        let Some((last, period)) = self.on(number).refresh else {
            return;
        };
        let kept = self.kept(number, period);
        let display = self.on(number);
        display.meant = None;
        let since = now.saturating_sub(last);
        if since < FOLLOWED {
            let passed = since.as_nanos() / period.as_nanos().max(1);
            let next = last + period * (passed as u32 + 1);
            let in_time = next.saturating_sub(now) >= kept;
            display.meant = in_time.then_some((picture, next));
        }
    }

    /// The display showed picture `picture`; whether what is kept changed.
    pub(super) fn shown(&mut self, number: u32, picture: u32, shown: Shown) -> bool {
        let display = self.on(number);
        let meant = display.meant.take().filter(|&(p, _)| p == picture);
        // Scanned out as it is, nothing was drawn; and torn or at a rate that
        // varies, there is no refresh to be in time for.
        let told = shown.flags & (kind::VSYNC | kind::ZERO_COPY | kind::VARIABLE_RATE);
        if told != kind::VSYNC || shown.refresh == 0 {
            display.refresh = None;
            return false;
        }
        let period = Duration::from_nanos(shown.refresh.into());
        display.refresh = Some((shown.at, period));
        let (step, before) = (period / 12, display.more);
        if meant.is_some_and(|(_, at)| shown.at > at + period / 8) {
            let last = display.missed.replace(shown.at);
            if last.is_some_and(|at| shown.at.saturating_sub(at) <= AGAIN) {
                display.more = (display.more + step).min(period / 2);
            }
        } else if display.more > Duration::ZERO
            && display.missed.is_some_and(|at| shown.at > at + CALM)
        {
            display.missed = Some(shown.at);
            display.more = display.more.saturating_sub(step);
        }
        display.more != before
    }
}

#[cfg(test)]
mod tests;
