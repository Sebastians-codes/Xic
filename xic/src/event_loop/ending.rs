//! Ending for good: what cannot be gone on from ends the loop in order, and
//! the run with an error, so that whoever started us hears of it.

use std::io;

use super::{EventLoop, Input};
use crate::backend::Event;
use crate::log::Level;

impl EventLoop {
    /// Ends the loop on `error`, which `run` then returns; the first one
    /// counts.
    pub fn fail(&mut self, error: io::Error) {
        crate::log!(Level::Error, "{error}");
        self.failed.get_or_insert(error);
        self.input(Input::Backend(Event::Closed));
    }

    pub(super) fn outcome(&mut self) -> io::Result<()> {
        self.failed.take().map_or(Ok(()), Err)
    }
}
