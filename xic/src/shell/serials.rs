//! Configure serials sent and not yet acknowledged.

use std::collections::VecDeque;

/// A client further behind than this loses its oldest serials.
const MOST: usize = 128;

#[derive(Debug, Default)]
pub struct Serials {
    sent: VecDeque<u32>,
    acknowledged: bool,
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
        true
    }

    /// No configure is still to be acknowledged.
    pub fn settled(&self) -> bool {
        self.sent.is_empty()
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
