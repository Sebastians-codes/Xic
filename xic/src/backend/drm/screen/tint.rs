//! A screen's colours: told with its pictures, or without one.

use std::io;
use std::time::Duration;

use super::{Gpu, Screen};
use crate::backend::drm::atomic::Request;
use crate::backend::drm::card::Card;
use crate::backend::drm::flips::Source;
use crate::backend::drm::uapi;
use crate::log::Level;

/// How soon a step the kernel was not ready for is tried again.
const AGAIN: Duration = Duration::from_millis(10);

impl Screen {
    /// Adds to `request` what the display is to be told of colours, if
    /// anything; `picture` says it shows one.
    pub(super) fn tell_tint(
        &mut self,
        card: &Card,
        request: &mut Request,
        (setting, picture): (bool, bool),
    ) -> bool {
        let pipe = &self.plan.pipe;
        if picture {
            self.tint.pictured(self.now);
        }
        let how = (setting, picture);
        let told = self.tint.tell(card, pipe, request, self.now, how);
        if told && !picture {
            // The one on screen, once more: a flip like any other, which
            // every driver tells the end of.
            let front = match self.flips.front() {
                Some(Source::Image(image)) => Some(self.scanout[image].framebuffer),
                Some(Source::Client { serial, .. }) => self.direct.of(serial),
                Some(Source::Kept) | None => None,
            };
            if let Some(framebuffer) = front {
                request.add(pipe.flip(framebuffer, None));
            }
        }
        told
    }

    /// Whether the colours in `request` are why the kernel refused it: the
    /// rest is then to be tried again at once.
    pub(super) fn tint_at_fault(
        &mut self,
        card: &Card,
        request: &Request,
        flags: u32,
        error: &io::Error,
    ) -> bool {
        let flags = flags & uapi::ATOMIC_ALLOW_MODESET;
        let pipe = &self.plan.pipe;
        let fault = self.tint.at_fault(card, pipe, request, flags, self.now);
        if fault {
            crate::log!(
                Level::Warn,
                "{}: the night light was refused: {error}",
                self.way()
            );
            (self.want, self.refused) = (true, true);
        }
        fault
    }

    /// When a commit of colours alone is to be made, if one can be then.
    pub fn tint_due(&self) -> Option<Duration> {
        let due = self.tint.due()?;
        let can = self.flips.ready() && !self.flips.modeset_due() && self.flips.front().is_some();
        can.then_some(due)
    }

    /// Tells the display its colours by a commit of their own, if it is time
    /// and no picture took them along.
    pub fn move_tint(&mut self, gpu: &mut Gpu, card: &Card, now: Duration) -> io::Result<()> {
        if self.tint_due().is_none_or(|due| due > now) {
            return Ok(());
        }
        self.now = now;
        let want = self.want;
        let commit = self.flips.picture(Source::Kept, false);
        self.commit(gpu, card, &[], commit, false)?;
        self.want |= want;
        // Not taken just now.
        if self.tint.due().is_some_and(|due| due <= now) {
            self.tint.postpone(now + AGAIN);
        }
        Ok(())
    }
}
