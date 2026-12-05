//! Where the picture goes and time comes from: what the loop asks of any
//! backend that shows frames. Headless, nothing is drawn.

use std::io;
use std::os::fd::BorrowedFd;
use std::time::Duration;

use crate::backend::drm::Drm;
use crate::backend::headless::Headless;
use crate::backend::nested::{Nested, Presented};
use crate::render::cpu::Pixels;
use crate::render::scene::Scene;

pub(super) enum Backend {
    Headless(Headless),
    Nested(Box<Nested>),
    Tty(Box<Drm>),
}

impl Backend {
    pub(super) fn now(&self) -> Duration {
        match self {
            Backend::Headless(backend) => backend.now(),
            Backend::Nested(nested) => nested.clock.now(),
            Backend::Tty(drm) => drm.now(),
        }
    }

    /// Moves a manual clock; a real one moves by itself.
    pub(super) fn advance(&mut self, by: Duration) -> Duration {
        match self {
            Backend::Headless(backend) => return backend.advance(by),
            Backend::Nested(nested) => nested.clock.advance(by),
            Backend::Tty(drm) => drm.clock.advance(by),
        }
        self.now()
    }

    /// Whether another picture can be shown now; `None` where none ever is.
    pub(super) fn ready(&self) -> Option<bool> {
        match self {
            Backend::Headless(_) => None,
            Backend::Nested(nested) => Some(nested.ready()),
            Backend::Tty(drm) => Some(drm.ready()),
        }
    }

    pub(super) fn present(
        &mut self,
        scene: &Scene,
        again: bool,
        pixels: &mut impl Pixels,
    ) -> io::Result<Presented> {
        match self {
            Backend::Headless(_) => Ok(Presented::Done),
            Backend::Nested(nested) => nested.present(scene, again, pixels),
            Backend::Tty(drm) => drm.present(scene, again, pixels),
        }
    }

    pub(super) fn take_read_fence(&mut self) -> Option<BorrowedFd<'_>> {
        match self {
            Backend::Headless(_) => None,
            Backend::Nested(nested) => nested.take_read_fence(),
            Backend::Tty(drm) => drm.take_read_fence(),
        }
    }

    pub(super) fn reads_clients(&self) -> bool {
        match self {
            Backend::Headless(_) => false,
            Backend::Nested(nested) => nested.reads_clients(),
            Backend::Tty(drm) => drm.reads_clients(),
        }
    }

    pub(super) fn take_composed(&mut self) -> Option<u32> {
        match self {
            Backend::Headless(_) => None,
            Backend::Nested(nested) => nested.take_composed(),
            Backend::Tty(drm) => drm.take_composed(),
        }
    }

    /// Whether a frame is reading clients' dmabufs with nothing to tell them
    /// when it is done; `None` where no frame is drawn.
    pub(super) fn reading(&self) -> Option<bool> {
        match self {
            Backend::Headless(_) => None,
            Backend::Nested(nested) => Some(nested.reading()),
            Backend::Tty(drm) => Some(drm.reading()),
        }
    }

    pub(super) fn gpu_wait(&self) -> Option<BorrowedFd<'_>> {
        match self {
            Backend::Headless(_) => None,
            Backend::Nested(nested) => nested.gpu_wait(),
            Backend::Tty(drm) => drm.gpu_wait(),
        }
    }

    pub(super) fn gpu_signalled(&mut self) -> io::Result<()> {
        match self {
            Backend::Headless(_) => Ok(()),
            Backend::Nested(nested) => {
                nested.gpu_signalled();
                Ok(())
            }
            Backend::Tty(drm) => drm.gpu_signalled(),
        }
    }

    /// Writes out what is queued for whoever shows us.
    pub(super) fn flush(&mut self) -> io::Result<()> {
        match self {
            Backend::Nested(nested) => nested.flush(),
            Backend::Headless(_) | Backend::Tty(_) => Ok(()),
        }
    }
}
