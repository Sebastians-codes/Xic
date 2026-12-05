//! While a frame reads clients' dmabufs and nothing tells them when it is
//! done (no fence goes with them), none is given back: what is let go waits
//! until the frame is drawn.

use super::{Cx, Fault, Server};
use crate::surface::shm::Memory;
use crate::surface::{BufferId, Effect};

impl Cx<'_> {
    /// Whether letting go of `buffer` has to wait; if so it is kept to be let
    /// go later.
    pub(super) fn defer(&mut self, buffer: BufferId, point: Option<u32>) -> bool {
        let found = self.resources.shm.buffer(buffer);
        let dmabuf = found.is_some_and(|b| matches!(b.memory, Memory::Dmabuf(_)));
        if !(self.shared.reading && dmabuf) {
            return false;
        }
        self.resources.deferred.push((buffer, point));
        true
    }

    /// Lets go of everything that waited.
    fn release_deferred(&mut self) -> Result<(), Fault> {
        let mut deferred = std::mem::take(&mut self.resources.deferred);
        let result = deferred
            .drain(..)
            .try_for_each(|(buffer, point)| self.surface_effect(Effect::Drop(buffer, point)));
        // Given back for its capacity.
        self.resources.deferred = deferred;
        result
    }
}

impl Server {
    /// Whether a frame is reading clients' dmabufs.
    pub fn reading(&self) -> bool {
        self.shared.reading
    }

    /// Whether a client waits for a dmabuf it let go while a frame reads it.
    pub fn releases_deferred(&self) -> bool {
        self.shared.reading
            && self
                .clients()
                .any(|(_, c)| !c.resources.deferred.is_empty())
    }

    pub fn set_reading(&mut self, reading: bool) {
        self.shared.reading = reading;
        if !reading {
            self.every_client(|cx| cx.release_deferred());
        }
    }
}
