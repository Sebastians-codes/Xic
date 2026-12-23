//! Configure serials sent and not yet acknowledged.

use std::collections::VecDeque;

/// A client further behind than this loses its oldest serials.
const MOST: usize = 128;

#[derive(Debug, Default)]
pub struct Serials {
    sent: VecDeque<u32>,
    acknowledged: bool,
    /// One was acknowledged and no commit has followed.
    unapplied: bool,
}

impl Serials {
    pub fn sent(&mut self, serial: u32) {
        if self.sent.len() == MOST {
            self.sent.pop_front();
        }
        self.sent.push_back(serial);
    }

    /// Takes an acknowledgement; older serials are settled with it. False for
    /// one not outstanding.
    #[must_use]
    pub fn acknowledge(&mut self, serial: u32) -> bool {
        let Some(at) = self.sent.iter().position(|&s| s == serial) else {
            return false;
        };
        self.sent.drain(..=at);
        self.acknowledged = true;
        self.unapplied = true;
        true
    }

    /// No configure is still to be acknowledged.
    pub fn settled(&self) -> bool {
        self.sent.is_empty()
    }

    /// The surface committed: what was acknowledged is in effect.
    pub fn committed(&mut self) {
        self.unapplied = false;
    }

    /// Whether a configure is still on its way to the screen: not yet
    /// acknowledged, or not yet committed.
    pub fn outstanding(&self) -> bool {
        !self.settled() || self.unapplied
    }

    /// Some configure has been acknowledged.
    pub fn acknowledged(&self) -> bool {
        self.acknowledged
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_outstanding_serials_in_order() {
        let mut serials = Serials::default();
        (1..4).for_each(|s| serials.sent(s));
        assert!(!serials.acknowledged());
        assert!(serials.acknowledge(2));
        assert!(serials.acknowledge(3));
        assert!(serials.acknowledged());
    }

    #[test]
    fn accepts_as_answered_only_what_was_acknowledged_and_committed() {
        let mut serials = Serials::default();
        assert!(!serials.outstanding());
        serials.sent(1);
        serials.committed();
        assert!(serials.outstanding(), "not acknowledged");
        assert!(serials.acknowledge(1));
        assert!(serials.outstanding(), "not committed");
        serials.committed();
        assert!(!serials.outstanding());
    }

    #[test]
    fn rejects_unsent_settled_and_forgotten_serials() {
        let mut serials = Serials::default();
        assert!(!serials.acknowledge(1));
        (1..=MOST as u32 + 1).for_each(|s| serials.sent(s));
        assert!(!serials.acknowledge(1), "pushed out");
        assert!(serials.acknowledge(5));
        assert!(!serials.acknowledge(4), "settled by a later one");
        assert!(!serials.acknowledge(5));
    }
}
