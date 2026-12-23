//! Handing a picture to the kernel: the mode set or flip that shows it, and
//! what comes of the answer.

use std::io;
use std::os::fd::{AsFd, AsRawFd};

use super::{Gpu, Screen, failed};
use crate::backend::drm::atomic::{Pipe, Request};
use crate::backend::drm::card::Card;
use crate::backend::drm::flips::{Commit, Source};
use crate::backend::drm::{plan, uapi};
use crate::backend::nested::Presented;
use crate::log::Level;

/// Whether the kernel refused the request itself, not just for now or for
/// whoever we are.
fn rejected(error: &io::Error) -> bool {
    !matches!(error.raw_os_error(), Some(libc::EACCES | libc::EBUSY))
}

impl Screen {
    /// Flips to what the commit shows, setting the mode first if that is due.
    /// `new` says the image was just drawn, which its fence goes with.
    pub fn commit(
        &mut self,
        gpu: &mut Gpu,
        card: &Card,
        kept: &[Pipe],
        mut commit: Commit,
        new: bool,
    ) -> io::Result<Presented> {
        let framebuffer = match commit.source {
            Source::Image(image) => Some(self.scanout[image].framebuffer),
            Source::Client { serial, .. } => self.direct.of(serial),
            Source::Kept => None,
        };
        if framebuffer.is_none() && commit.source != Source::Kept {
            self.flips.done_with(Some(commit.source));
            return Ok(Presented::Later);
        }
        let pipe = self.plan.pipe;
        let fence = gpu.fence.as_ref().filter(|_| new).map(AsFd::as_fd);
        let fence = fence
            .map(|f| f.as_raw_fd())
            .filter(|_| pipe.in_fence.is_some());
        if new && gpu.fence.is_some() && fence.is_none() {
            gpu.renderer.finish().map_err(|e| failed("Vulkan", e))?;
        }
        let mut flags = uapi::PAGE_FLIP_EVENT | uapi::ATOMIC_NONBLOCK;
        let setting = self.flips.modeset_due();
        let mut request: Request = match framebuffer {
            Some(framebuffer) if setting => {
                flags |= uapi::ATOMIC_ALLOW_MODESET;
                let others = plan::others(card, &[kept, &[pipe]].concat())?;
                self.modeset(framebuffer, fence, &others)
            }
            framebuffer => {
                let flip = framebuffer.map(|f| pipe.flip(f, fence));
                let mut request = flip.unwrap_or_default();
                if let Some(on) = self.vrr.change() {
                    pipe.vary(&mut request, on);
                    // Should the driver need a mode set for it, it may.
                    flags |= uapi::ATOMIC_ALLOW_MODESET;
                }
                request
            }
        };
        let steps = self.tell_small(&mut request, setting);
        let tinted = self.tell_tint(card, &mut request, (setting, framebuffer.is_some()));
        // What it was to tell could not be made: the kernel would refuse an
        // empty request, and that is no reason to set the mode.
        if request.is_empty() {
            self.flips.done_with(Some(commit.source));
            return Ok(Presented::Later);
        }
        // Only a flip that changes nothing but the framebuffer may tear.
        let alone = !setting
            && self.vrr.change().is_none()
            && fence.is_none()
            && steps == [None; 2]
            && !tinted;
        commit.tear &= self.tearing.flip(self.flips.front(), commit.source, alone);
        let sent = self.send(card, &request, flags, &mut commit);
        self.tint.answered(card, sent.is_ok(), self.now);
        match sent {
            Ok(()) => {
                if commit.source != Source::Kept {
                    crate::backend::cpu_time::trace_sent(commit.picture, self.number);
                }
                self.small_told(steps, commit.again);
                self.committed(commit);
                Ok(Presented::Done)
            }
            // The display was taken from us before we heard of the switch.
            Err(e) if e.raw_os_error() == Some(libc::EACCES) => {
                crate::log!(Level::Info, "the display is not ours just now");
                self.flips.done_with(Some(commit.source));
                self.flips.pause();
                Ok(Presented::Later)
            }
            // Another display's change is still under way.
            Err(e) if e.raw_os_error() == Some(libc::EBUSY) => {
                crate::log!(Level::Debug, "{}: not yet", self.plan.name);
                // The image holds the picture already: it is shown next time.
                self.flips.done_with(Some(commit.source));
                (self.want, self.refused) = (true, true);
                Ok(Presented::Later)
            }
            Err(e) => {
                self.flips.done_with(Some(commit.source));
                if tinted && self.tint_at_fault(card, &request, flags, &e)
                    || self.small_at_fault(card, &request, steps, flags, &e)
                {
                    return Ok(Presented::Later);
                }
                match commit.source {
                    Source::Client { serial, .. } => self.refused_directly(serial, &e),
                    Source::Image(_) | Source::Kept => {
                        self.refusal(card, kept, &request, (setting, flags), &e)
                    }
                }
                Ok(Presented::Later)
            }
        }
    }

    /// Notes what the kernel took.
    fn committed(&mut self, commit: Commit) {
        self.went(commit);
        self.flips.committed(commit);
        if self.vrr.committed() {
            let on = if self.vrr.on() { "on" } else { "off" };
            crate::log!(Level::Info, "{}: VRR {on}", self.plan.name);
        }
        (self.want, self.refused) = (false, false);
    }

    /// Hands the kernel the request, tearing if the commit is to; where it
    /// will not tear, the flip waits for the refresh after all.
    fn send(
        &mut self,
        card: &Card,
        request: &Request,
        flags: u32,
        commit: &mut Commit,
    ) -> io::Result<()> {
        let token = u64::from(self.number) << 32 | u64::from(commit.picture);
        if commit.tear {
            match card.commit(request, flags | uapi::PAGE_FLIP_ASYNC, token) {
                Ok(()) => {
                    self.tearing.went();
                    return Ok(());
                }
                Err(error) if rejected(&error) => {
                    crate::log!(Level::Info, "{}: no tearing flip: {error}", self.plan.name);
                    self.tearing.refused();
                    commit.tear = false;
                }
                Err(error) => return Err(error),
            }
        }
        card.commit(request, flags, token)
    }
}
