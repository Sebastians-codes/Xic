//! Where the picture goes and time comes from: what the loop asks of any
//! backend that shows frames, and what its renderer offers clients. Headless,
//! nothing is drawn.

use std::io;
use std::os::fd::BorrowedFd;
use std::time::Duration;

use super::EventLoop;
use crate::backend::drm::Drm;
use crate::backend::drm_node::DrmNode;
use crate::backend::headless::Headless;
use crate::backend::nested::{Nested, Presented};
use crate::desktop::{Desktop, Options};
use crate::record::Record;
use crate::render::capture::{self, Picture, Progress};
use crate::render::cpu::Pixels;
use crate::render::scene::{Element, Scene, SurfaceKey};
use crate::render::vulkan::Renderer;
use crate::render::vulkan::ahead::Importer;
use crate::server::{Lent, Settings};
use crate::surface::dmabuf::Offered;

impl EventLoop {
    /// Headless on the system's clock, for tests of what the clock of the
    /// others hides by standing still.
    pub fn headless_in_real_time() -> Self {
        let backend = Backend::Headless(Headless::on_real_time());
        Self::new(Settings::default(), backend, Options::default())
    }

    /// Offers clients dmabufs, as a renderer that samples them does.
    pub fn offer_dmabuf(&mut self, node: DrmNode, formats: Vec<Offered>) {
        self.record(&Record::Offer {
            device: node.device(),
            formats: formats.clone(),
        });
        self.server.offer_dmabuf(node, formats);
    }

    /// Has `importer` import clients' dmabufs from now on, ahead of the first
    /// picture that shows them.
    pub fn use_importer(&mut self, importer: Importer) {
        self.server.shared.importer = Some(importer);
    }
}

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

    /// Whether another picture of monitor `number` can be shown now.
    pub(super) fn ready(&self, number: u32) -> bool {
        match self {
            Backend::Headless(_) => false,
            Backend::Nested(nested) => nested.ready(),
            Backend::Tty(drm) => drm.ready(number),
        }
    }

    /// Something may look otherwise on any monitor.
    pub(super) fn changed(&mut self) {
        if let Backend::Tty(drm) = self {
            drm.want_all();
        }
    }

    /// Whether monitor `number` is due a picture, `new` saying something
    /// changed just now.
    pub(super) fn wanted(&self, number: u32, new: bool) -> bool {
        match self {
            Backend::Tty(drm) => drm.wanted(number),
            Backend::Headless(_) | Backend::Nested(_) => new,
        }
    }

    /// A picture could not go out now: it is wanted still. Each of the tty's
    /// monitors remembers that for itself.
    pub(super) fn later(&self, desktop: &mut Desktop) {
        if !matches!(self, Backend::Tty(_)) {
            desktop.redraw();
        }
    }

    pub(super) fn present(
        &mut self,
        number: u32,
        scene: &Scene,
        (again, direct): (bool, bool),
        pixels: &mut impl Pixels,
    ) -> io::Result<Presented> {
        match self {
            Backend::Headless(_) => Ok(Presented::Done),
            Backend::Nested(nested) => nested.present(scene, again, pixels),
            Backend::Tty(drm) => drm.present(number, scene, (again, direct), pixels),
        }
    }

    /// Moves the loans of clients' buffers that are over into `into`; only a
    /// display reads them directly.
    pub(super) fn take_returned(&mut self, into: &mut Vec<Lent>) {
        if let Backend::Tty(drm) = self {
            drm.take_returned(into);
        }
    }

    /// Takes monitor `number`'s pointer onto a plane of its own; false if it
    /// is to be composed into the picture, as everywhere but on a display.
    pub(super) fn point(
        &mut self,
        number: u32,
        elements: &[Element],
        pixels: &mut impl Pixels,
    ) -> bool {
        match self {
            Backend::Tty(drm) => drm.point(number, elements, pixels),
            Backend::Headless(_) | Backend::Nested(_) => false,
        }
    }

    /// Moves the pointers' planes that are due by themselves.
    pub(super) fn move_pointers(&mut self) -> io::Result<()> {
        match self {
            Backend::Tty(drm) => drm.move_pointers(),
            Backend::Headless(_) | Backend::Nested(_) => Ok(()),
        }
    }

    /// Tells the displays the colours that are due by themselves.
    pub(super) fn move_colours(&mut self) -> io::Result<()> {
        match self {
            Backend::Tty(drm) => drm.move_colours(),
            Backend::Headless(_) | Backend::Nested(_) => Ok(()),
        }
    }

    /// Starts drawing `scene`, a picture of monitor `number`, for a program
    /// that captures it. The CPU's is drawn when this returns.
    pub(super) fn capture(
        &mut self,
        number: u32,
        scene: &Scene,
        picture: Picture<'_>,
        pixels: &mut impl Pixels,
    ) -> Result<(), String> {
        match self {
            Backend::Headless(_) => capture::cpu(scene, picture, pixels),
            Backend::Nested(nested) => nested.capture(scene, picture, pixels),
            Backend::Tty(drm) => drm.capture(number, scene, picture, pixels),
        }
    }

    /// The renderer that draws on a GPU, where one does.
    pub(super) fn renderer(&mut self) -> Option<&mut Renderer> {
        match self {
            Backend::Headless(_) => None,
            Backend::Nested(nested) => nested.renderer(),
            Backend::Tty(drm) => Some(drm.renderer()),
        }
    }

    pub(super) fn draws_on_gpu(&mut self) -> bool {
        self.renderer().is_some()
    }

    /// How the GPU's capture is doing; `None` where the CPU draws.
    pub(super) fn captured(&mut self) -> Option<Progress<'_>> {
        self.renderer().map(Renderer::captured)
    }

    /// Lets go of what captures read back were drawn into.
    pub(super) fn forget_captures(&mut self) {
        if let Some(renderer) = self.renderer() {
            renderer.forget_captures();
        }
    }

    /// Whether the GPU keeps the picture `key` names.
    pub(super) fn keeps(&mut self, key: SurfaceKey) -> bool {
        self.renderer().is_some_and(|r| r.keeps(key))
    }

    /// Lets go of the pictures the GPU keeps, once no frame shows one.
    pub(super) fn forget_kept(&mut self) {
        if let Some(renderer) = self.renderer() {
            renderer.forget_kept();
        }
    }

    /// The fence of the capture being drawn.
    pub(super) fn capture_fence(&mut self) -> Option<BorrowedFd<'_>> {
        self.renderer()?.capture_fence()
    }

    /// Whether a capture can be drawn now without waiting for anything. If a
    /// frame is still being drawn, its end is watched for from now on.
    /// `deferred` says clients wait for dmabufs the frame reads.
    pub(super) fn free_to_capture(&mut self, deferred: bool) -> bool {
        // Whoever waits to hear of the GPU would lose that word to a drawing.
        if self.gpu_wait(deferred).is_some() {
            return false;
        }
        // One that fails says so when drawn with.
        let busy = self.renderer().is_some_and(|r| r.busy().unwrap_or(false));
        if busy {
            match self {
                Backend::Headless(_) => {}
                Backend::Nested(nested) => nested.await_gpu(),
                Backend::Tty(drm) => drm.await_gpu(),
            }
        }
        !busy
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

    pub(super) fn take_composed(&mut self, number: u32) -> Option<u32> {
        match self {
            Backend::Headless(_) => None,
            Backend::Nested(nested) => nested.take_composed(),
            Backend::Tty(drm) => drm.take_composed(number),
        }
    }

    /// What the GPU took for the last picture it finished, once; `None` where
    /// that is not known, or nothing waits for a refresh.
    pub(super) fn take_drawn(&mut self) -> Option<Duration> {
        match self {
            Backend::Headless(_) | Backend::Nested(_) => None,
            Backend::Tty(drm) => drm.take_drawn(),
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

    pub(super) fn gpu_wait(&self, deferred: bool) -> Option<BorrowedFd<'_>> {
        match self {
            Backend::Headless(_) => None,
            Backend::Nested(nested) => nested.gpu_wait(deferred),
            Backend::Tty(drm) => drm.gpu_wait(deferred),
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
