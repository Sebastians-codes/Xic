//! When what changed is to be written: soon after the first change, and
//! later after a window closed. Apps ended by a shutdown close theirs one
//! after the other, a moment before xic is ended itself: what is written
//! already is then still of all of them.

use std::time::Duration;

/// From the first change not yet written until it is.
const SOON: Duration = Duration::from_secs(5);
/// And from the last window closed.
const CLOSED: Duration = Duration::from_secs(10);
/// However many close, it is written this long after the first change.
const LATEST: Duration = Duration::from_secs(30);

/// Armed only while a change is unwritten.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Due {
    /// When the first unwritten change was, and when all are to be written.
    armed: Option<(Duration, Duration)>,
}

impl Due {
    pub fn at(&self) -> Option<Duration> {
        self.armed.map(|(_, due)| due)
    }

    /// Something changed, a window having `closed` or not.
    pub fn changed(&mut self, now: Duration, closed: bool) {
        let (first, due) = self.armed.unwrap_or((now, now + SOON));
        let due = match closed {
            true => due.max(now + CLOSED).min(first + LATEST),
            false => due,
        };
        self.armed = Some((first, due));
    }

    /// It could not be written now: again a while later.
    pub fn again(&mut self, now: Duration) {
        self.armed = Some((now, now + SOON));
    }

    /// It is written, or need not be.
    pub fn done(&mut self) {
        self.armed = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn s(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn nothing_is_due_without_a_change_nor_once_written() {
        let mut due = Due::default();
        assert_eq!(due.at(), None);
        due.changed(s(1), false);
        due.done();
        assert_eq!(due.at(), None);
    }

    #[test]
    fn changes_are_written_five_seconds_after_the_first() {
        let mut due = Due::default();
        due.changed(s(1), false);
        due.changed(s(4), false);
        assert_eq!(due.at(), Some(s(6)));
    }

    #[test]
    fn a_closed_window_puts_it_off_but_not_for_ever() {
        let mut due = Due::default();
        due.changed(s(0), false);
        due.changed(s(3), true);
        assert_eq!(due.at(), Some(s(13)));
        due.changed(s(4), false);
        assert_eq!(due.at(), Some(s(13)), "and nothing else brings it forward");
        for second in 5..29 {
            due.changed(s(second), true);
        }
        assert_eq!(due.at(), Some(s(30)));
    }

    #[test]
    fn what_could_not_be_written_is_tried_again() {
        let mut due = Due::default();
        due.changed(s(0), false);
        due.again(s(5));
        assert_eq!(due.at(), Some(s(10)));
    }
}
