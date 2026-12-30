//! What the server asks of the system that no input says: how long a
//! client's descriptor is, whether a buffer is ready and which process
//! started which. A recording keeps the answers, and a replay, whose stand-ins would answer otherwise, gives
//! them back in the same order.

use std::collections::VecDeque;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// A descriptor's length, `None` if it would not say.
    Length(Option<u64>),
    /// A commit had to wait for its buffer, or not.
    Busy(bool),
    /// One client's process was started by another's, or not.
    Descends(bool),
}

#[derive(Debug, Default)]
pub enum Answers {
    /// The system is asked, and that is all.
    #[default]
    Asked,
    /// The same, and the answers are kept until the recorder takes them.
    Kept(Vec<Answer>),
    /// The recorded ones are given; with none left the system is asked.
    Given(Given),
}

#[derive(Debug)]
pub struct Given {
    pub queue: VecDeque<Answer>,
    /// A descriptor that is never ready, and the end that keeps it so.
    never: (UnixStream, UnixStream),
}

impl Answers {
    pub fn given() -> io::Result<Self> {
        Ok(Answers::Given(Given {
            queue: VecDeque::new(),
            never: UnixStream::pair()?,
        }))
    }

    fn next(&mut self) -> Option<Answer> {
        match self {
            Answers::Given(given) => given.queue.pop_front(),
            _ => None,
        }
    }

    fn keep(&mut self, answer: Answer) {
        if let Answers::Kept(kept) = self {
            kept.push(answer);
        }
    }

    pub fn length(&mut self, ask: impl FnOnce() -> Option<u64>) -> Option<u64> {
        let found = match self.next() {
            Some(Answer::Length(found)) => found,
            _ => ask(),
        };
        self.keep(Answer::Length(found));
        found
    }

    pub fn descends(&mut self, ask: impl FnOnce() -> bool) -> bool {
        let found = match self.next() {
            Some(Answer::Descends(found)) => found,
            _ => ask(),
        };
        self.keep(Answer::Descends(found));
        found
    }

    /// What a commit waits for: `ask` says, unless a recording does.
    pub fn busy(&mut self, ask: impl FnOnce() -> Option<OwnedFd>) -> Option<OwnedFd> {
        let found = match self.next() {
            Some(Answer::Busy(busy)) => match (self, busy) {
                // If it cannot be had, the buffer is shown as it is.
                (Answers::Given(given), true) => {
                    return given.never.0.try_clone().ok().map(OwnedFd::from);
                }
                _ => return None,
            },
            _ => ask(),
        };
        self.keep(Answer::Busy(found.is_some()));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::poll;
    use std::os::fd::AsFd;

    fn given(answers: &[Answer]) -> Answers {
        let mut all = Answers::given().unwrap();
        if let Answers::Given(given) = &mut all {
            given.queue.extend(answers);
        }
        all
    }

    #[test]
    fn gives_the_recorded_answers_and_asks_when_there_are_none() {
        let mut all = given(&[Answer::Length(Some(7)), Answer::Busy(true)]);
        assert_eq!(all.length(|| Some(1)), Some(7));
        let fence = all.busy(|| panic!("asked")).expect("busy");
        assert!(!poll::ready(fence.as_fd()).unwrap(), "never ready");
        assert_eq!(all.length(|| Some(1)), Some(1));
        let mut all = given(&[Answer::Busy(false)]);
        assert!(all.busy(|| panic!("asked")).is_none());
    }

    #[test]
    fn keeps_what_the_system_said() {
        let mut all = Answers::Kept(Vec::new());
        assert_eq!(all.length(|| None), None);
        assert!(all.busy(|| None).is_none());
        let Answers::Kept(kept) = all else {
            panic!("kept");
        };
        assert_eq!(kept, [Answer::Length(None), Answer::Busy(false)]);
    }
}
