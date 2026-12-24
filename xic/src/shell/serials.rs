//! Configure serials sent and not yet acknowledged.

use std::collections::VecDeque;

/// A client further behind than this loses its oldest serials.
const MOST: usize = 128;

#[derive(Debug, Default)]
pub struct Serials {
    sent: VecDeque<u32>,
    /// How often some were acknowledged, and how many of those a commit that
    /// took effect had followed.
    acks: u64,
    applied: u64,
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
        self.acks += 1;
        true
    }

    /// No configure is still to be acknowledged.
    pub fn settled(&self) -> bool {
        self.sent.is_empty()
    }

    /// How often some have been acknowledged: what a commit made now follows.
    pub fn acks(&self) -> u64 {
        self.acks
    }

    /// A commit took effect that followed `acks` acknowledgements.
    pub fn committed(&mut self, acks: u64) {
        self.applied = self.applied.max(acks).min(self.acks);
    }

    /// Whether a configure is still on its way to the screen: not yet
    /// acknowledged, or not yet committed.
    pub fn outstanding(&self) -> bool {
        !self.settled() || self.applied < self.acks
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_outstanding_serials_in_order() {
        let mut serials = Serials::default();
        (1..4).for_each(|s| serials.sent(s));
        assert_eq!(serials.acks(), 0);
        assert!(serials.acknowledge(2));
        assert!(serials.acknowledge(3));
        assert_eq!(serials.acks(), 2);
    }

    #[test]
    fn accepts_as_answered_only_what_was_acknowledged_and_committed() {
        let mut serials = Serials::default();
        assert!(!serials.outstanding());
        serials.sent(1);
        serials.committed(0);
        assert!(serials.outstanding(), "not acknowledged");
        assert!(serials.acknowledge(1));
        assert!(serials.outstanding(), "not committed");
        serials.committed(serials.acks());
        assert!(!serials.outstanding());
    }

    #[test]
    fn rejects_as_answered_what_was_acknowledged_after_the_commit() {
        let mut serials = Serials::default();
        (1..=2).for_each(|s| serials.sent(s));
        assert!(serials.acknowledge(1));
        let first = serials.acks();
        assert!(serials.acknowledge(2));
        serials.committed(first);
        assert!(serials.outstanding(), "the second is on its way");
        serials.committed(serials.acks());
        serials.committed(first);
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
