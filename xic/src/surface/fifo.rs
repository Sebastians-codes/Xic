//! The barrier of `fifo-v1`: set by a commit, cleared by the first refresh
//! after a picture holding that commit was latched; a commit that waits for
//! it takes effect only then. Pure.

use std::time::Duration;

use super::{SurfaceId, Surfaces};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Barrier {
    #[default]
    Clear,
    /// Set by a commit no picture holds yet.
    Set,
    /// In a picture made; the refresh after it clears it.
    Latched,
}

impl Surfaces {
    /// The time the surface's pending commit names, unless it is a
    /// synchronized subsurface's, which waits for its parent instead.
    pub fn timed(&self, id: SurfaceId) -> Option<Duration> {
        let timestamp = self.get(id)?.pending.timestamp;
        timestamp.filter(|_| !self.synchronized(id))
    }

    /// Whether the surface has content nobody sees, and nothing else of the
    /// client is in sight either. Its timed and queued commits then wait to
    /// be seen, so that the client stops drawing as it would without frame
    /// callbacks. With something else in sight they run on: holding them
    /// would stop that too. A commit that takes the content away never waits.
    pub fn parked(&self, id: SurfaceId) -> bool {
        let unmapping = |s: &super::Surface| matches!(s.pending.attach, Some(None));
        self.mapped(id)
            && !self.get(id).is_none_or(unmapping)
            && !self.iter().any(|(other, _)| self.visible(other))
    }

    /// Whether the surface's pending commit has to wait: it asks to, and the
    /// barrier stands on a surface in sight, or on one [`Surfaces::parked`].
    /// A synchronized subsurface never waits.
    pub fn barred(&self, id: SurfaceId) -> bool {
        let Some(surface) = self.get(id) else {
            return false;
        };
        surface.pending.wait_barrier
            && surface.current.barrier != Barrier::Clear
            && !self.synchronized(id)
            && (self.visible(id) || self.parked(id))
    }

    /// A picture of what is in sight was made.
    pub fn latch(&mut self) {
        for index in 0..self.all.capacity() {
            let Some(id) = self.all.handle_at(index) else {
                continue;
            };
            if !self.visible(id) || !self.on_beat(id) {
                continue;
            }
            if let Some(surface) = self.all.get_mut(id)
                && surface.current.barrier == Barrier::Set
            {
                surface.current.barrier = Barrier::Latched;
            }
        }
    }

    /// A refresh passed: latched barriers clear, and with `all`, where nobody
    /// says what a picture holds, every one a refresh can have shown.
    pub fn refreshed(&mut self, all: bool) {
        for index in 0..self.all.capacity() {
            let Some(id) = self.all.handle_at(index) else {
                continue;
            };
            if !self.on_beat(id) {
                continue;
            }
            let hidden = self.mapped(id) && !self.visible(id);
            if let Some(surface) = self.all.get_mut(id)
                && (all && !hidden || surface.current.barrier == Barrier::Latched)
            {
                surface.current.barrier = Barrier::Clear;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::Attached;
    use crate::surface::shm::{Layout, Shm, XRGB8888};

    /// A surface in sight with content, whose commit waits.
    fn waiting() -> (Surfaces, SurfaceId) {
        let mut shm = Shm::default();
        let pool = shm.add_pool((), 64).unwrap();
        let layout = Layout {
            offset: 0,
            width: 4,
            height: 4,
            stride: 16,
            format: XRGB8888,
        };
        let buffer = shm.create_buffer(pool, layout, 9).unwrap();
        let mut surfaces = Surfaces::default();
        let id = surfaces.create();
        let surface = surfaces.get_mut(id).unwrap();
        surface.shown = true;
        surface.current.buffer = Some(Attached {
            buffer,
            width: 4,
            height: 4,
            release: None,
        });
        surface.current.barrier = Barrier::Set;
        surface.pending.wait_barrier = true;
        (surfaces, id)
    }

    #[test]
    fn accepts_a_waiting_commit_once_its_barrier_was_latched_and_refreshed() {
        let (mut surfaces, id) = waiting();
        surfaces.refreshed(false);
        assert!(surfaces.barred(id), "not yet in a picture");
        surfaces.latch();
        assert!(surfaces.barred(id), "not yet refreshed");
        surfaces.refreshed(false);
        assert!(!surfaces.barred(id));
    }

    #[test]
    fn accepts_a_hidden_surface_as_parked_only_with_nothing_in_sight() {
        let (mut surfaces, id) = waiting();
        assert!(!surfaces.parked(id), "in sight");
        surfaces.get_mut(id).unwrap().shown = false;
        assert!(surfaces.parked(id) && surfaces.barred(id));
        surfaces.refreshed(true);
        assert!(surfaces.barred(id), "no refresh showed it");
        surfaces.get_mut(id).unwrap().pending.attach = Some(None);
        assert!(!surfaces.parked(id), "taking its content away");
    }

    #[test]
    fn rejects_waiting_without_a_barrier_a_wish_or_sight() {
        let (mut surfaces, id) = waiting();
        surfaces.get_mut(id).unwrap().pending.wait_barrier = false;
        assert!(!surfaces.barred(id));
        let (mut surfaces, id) = waiting();
        surfaces.get_mut(id).unwrap().current.barrier = Barrier::Clear;
        assert!(!surfaces.barred(id));
        // Unmapped, nothing of it can be in sight or hidden.
        let (mut surfaces, id) = waiting();
        surfaces.get_mut(id).unwrap().current.buffer = None;
        assert!(!surfaces.barred(id));
    }

    #[test]
    fn without_a_display_that_tells_every_refresh_clears() {
        let (mut surfaces, id) = waiting();
        surfaces.refreshed(true);
        assert!(!surfaces.barred(id));
    }
}
