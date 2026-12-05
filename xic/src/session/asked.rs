//! The calls sent whose replies have not come. Pure.

use super::Device;

/// The most calls waiting at once; a machine has far fewer devices.
const MOST: usize = 128;

/// What was asked of logind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Take(Device),
    Release(Device),
    /// Bring this virtual terminal to the screen.
    Switch(u32),
}

#[derive(Debug, Default)]
pub struct Asked {
    /// By serial: the request, and whether its answer still matters.
    waiting: Vec<(u32, Request, bool)>,
}

impl Asked {
    /// Whether one more call may wait.
    pub fn room(&self) -> bool {
        self.waiting.len() < MOST
    }

    pub fn sent(&mut self, serial: u32, request: Request) {
        self.waiting.push((serial, request, true));
    }

    /// `device` is being given back: a take still waiting for it no longer
    /// matters.
    pub fn unwanted(&mut self, device: Device) {
        let takes = self.waiting.iter_mut();
        takes
            .filter(|w| w.1 == Request::Take(device))
            .for_each(|w| w.2 = false);
    }

    /// The call of `serial` was answered: what it was, and whether the answer
    /// still matters.
    pub fn answered(&mut self, serial: u32) -> Option<(Request, bool)> {
        let at = self.waiting.iter().position(|w| w.0 == serial)?;
        let (_, request, wanted) = self.waiting.remove(at);
        Some((request, wanted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CARD: Device = Device {
        major: 226,
        minor: 1,
    };

    #[test]
    fn accepts_each_answer_once_and_a_take_given_up_since_as_unwanted() {
        let mut asked = Asked::default();
        asked.sent(5, Request::Take(CARD));
        asked.sent(6, Request::Switch(2));
        asked.unwanted(CARD);
        asked.sent(7, Request::Take(CARD));
        assert_eq!(asked.answered(6), Some((Request::Switch(2), true)));
        assert_eq!(asked.answered(5), Some((Request::Take(CARD), false)));
        assert_eq!(asked.answered(7), Some((Request::Take(CARD), true)));
        assert_eq!(asked.answered(7), None);
    }

    #[test]
    fn rejects_more_calls_than_may_wait() {
        let mut asked = Asked::default();
        (0..MOST as u32).for_each(|n| asked.sent(n, Request::Switch(n)));
        assert!(!asked.room());
        asked.answered(0);
        assert!(asked.room());
    }
}
