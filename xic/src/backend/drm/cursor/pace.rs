//! Which refreshes the screen's own pictures are due on, as far as the ones
//! shown tell, so that a commit of the cursor alone takes none of them. Pure.

use std::time::Duration;

/// A gap longer than this is no pace: what came before is forgotten.
const QUIET: Duration = Duration::from_millis(250);

/// When pictures were shown lately.
#[derive(Debug, Default)]
pub struct Pace {
    /// When the last one was.
    last: Option<Duration>,
    /// The time from one to the next, of the latest few; zero for none.
    gaps: [Duration; 4],
    next: usize,
}

impl Pace {
    /// A picture was shown at the refresh at `at`.
    pub fn shown(&mut self, at: Duration) {
        if let Some(last) = self.last {
            let gap = at.saturating_sub(last);
            if gap > QUIET {
                self.gaps = Default::default();
            } else {
                self.gaps[self.next] = gap;
                self.next = (self.next + 1) % self.gaps.len();
            }
        }
        self.last = Some(at);
    }

    /// Whether the refresh at `refresh`, `period` after the one before it,
    /// is free for something else: a commit pending until then costs a
    /// picture made meanwhile its refresh only if that is this one. The one
    /// right after a picture is never free: a client that wants every
    /// refresh and missed some would else be held to the pace it fell to.
    /// The next picture is expected the shortest of the latest gaps after
    /// the last; one more than a refresh overdue is not coming.
    pub fn spares(&self, refresh: Duration, period: Duration) -> bool {
        let Some(last) = self.last else {
            return true;
        };
        let gaps = self.gaps.iter().copied().filter(|g| !g.is_zero());
        let due = last.saturating_add(gaps.min().unwrap_or(period));
        let half = period / 2;
        let after = refresh > last.saturating_add(period + half);
        after && (refresh.saturating_add(half) < due || refresh > due.saturating_add(period + half))
    }
}

#[cfg(test)]
mod tests;
