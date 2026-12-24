//! What the pictures drawn cost the GPU, for whoever plans the next.

use std::time::Duration;

use super::Renderer;

impl Renderer {
    /// A picture was finished that took the GPU `took`.
    pub(super) fn note_drawn(&mut self, took: Duration) {
        self.took = self.took.max(Some(took));
    }

    /// The most a picture finished since this was last asked took the GPU.
    pub fn take_drawn(&mut self) -> Option<Duration> {
        self.took.take()
    }
}
