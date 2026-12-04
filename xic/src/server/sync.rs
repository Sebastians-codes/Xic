//! One client's explicit synchronization: the surfaces that use it, the
//! points waiting for their commit, and those to signal when a buffer is let
//! go.

use std::os::fd::BorrowedFd;
use std::rc::Rc;

use crate::backend::fence::Timeline;
use crate::log::Level;
use crate::surface::SurfaceId;
use crate::surface::sync::Pending;

/// The most timelines one client keeps: each holds a handle in the kernel.
pub const MOST_TIMELINES: usize = 1024;

/// A timeline a client imported. It lives while its object or a point does.
#[derive(Debug)]
pub struct Imported {
    pub timeline: Timeline,
    /// Counted by [`Sync::full`].
    _counted: Rc<()>,
}

pub type Point = (Rc<Imported>, u64);

/// A `wp_linux_drm_syncobj_surface_v1`.
#[derive(Debug)]
pub struct Synced {
    pub object: u32,
    pub surface: SurfaceId,
    pub pending: Pending<Rc<Imported>>,
}

#[derive(Debug, Default)]
pub struct Sync {
    pub surfaces: Vec<Synced>,
    /// By the number attached buffers carry; free places are reused.
    releases: Vec<Option<Point>>,
    counted: Rc<()>,
}

impl Sync {
    /// Whether no more timelines are taken.
    pub fn full(&self) -> bool {
        Rc::strong_count(&self.counted) > MOST_TIMELINES
    }

    pub fn imported(&self, timeline: Timeline) -> Rc<Imported> {
        Rc::new(Imported {
            timeline,
            _counted: Rc::clone(&self.counted),
        })
    }

    pub fn of(&mut self, surface: SurfaceId) -> Option<&mut Synced> {
        self.surfaces.iter_mut().find(|s| s.surface == surface)
    }

    /// Its object or its surface is gone: points not committed are dropped.
    pub fn forget(&mut self, gone: impl Fn(&Synced) -> bool) {
        self.surfaces.retain(|s| !gone(s));
    }

    /// Keeps a point until the buffer it came with is let go.
    pub fn keep(&mut self, release: Point) -> u32 {
        let free = self.releases.iter().position(Option::is_none);
        let at = free.unwrap_or_else(|| {
            self.releases.push(None);
            self.releases.len() - 1
        });
        self.releases[at] = Some(release);
        at as u32
    }

    /// The buffer kept as `number` is let go: its point is signalled once the
    /// fences of `buffer` have.
    pub fn release(&mut self, number: u32, buffer: Option<BorrowedFd<'_>>) {
        let kept = self
            .releases
            .get_mut(number as usize)
            .and_then(Option::take);
        let Some((imported, point)) = kept else {
            return;
        };
        if let Err(error) = imported.timeline.release(point, buffer) {
            crate::log!(
                Level::Warn,
                "a release point could not be signalled: {error}"
            );
        }
    }
}
