//! A screen's part in letting the card go: see `output/leaving.rs`.

use super::Screen;
use crate::backend::drm::atomic::Request;
use crate::backend::drm::card::Card;
use crate::backend::drm::flips::Source;
use crate::backend::drm::uapi;
use crate::log::Level;

impl Screen {
    /// Darkens the small planes, fixes the refresh rate and gives back the
    /// display's own white, by a commit that does not block.
    pub(in crate::backend::drm) fn quiet(&mut self, card: &Card) {
        let request = self.quieting();
        if request.is_empty() {
            return;
        }
        let commit = self.flips.picture(Source::Kept, false);
        let token = u64::from(self.number) << 32 | u64::from(commit.picture);
        let flags = uapi::PAGE_FLIP_EVENT | uapi::ATOMIC_NONBLOCK | uapi::ATOMIC_ALLOW_MODESET;
        match card.commit(&request, flags, token) {
            Ok(()) => {
                self.flips.committed(commit);
                self.vrr.fixed();
                self.tint.neutral();
            }
            Err(error) => {
                crate::log!(Level::Debug, "{}: left as it is: {error}", self.plan.name);
            }
        }
    }

    /// What `quiet` has to say.
    fn quieting(&self) -> Request {
        let mut request = Request::default();
        let pipe = &self.plan.pipe;
        if self.pointer.is_some() {
            pipe.small(pipe.pointer, &mut request, None);
        }
        if self.above.is_some() {
            pipe.small(pipe.above, &mut request, None);
        }
        if self.vrr.on() {
            pipe.vary(&mut request, false);
        }
        if self.tint.warm() {
            pipe.tint(&mut request, 0);
        }
        request
    }

    /// Closes the framebuffers that may be on screen: they stay there until
    /// something replaces them, and no display goes dark for their going.
    pub(in crate::backend::drm) fn leave_lit(&self, card: &Card) {
        let own = self.scanout.iter().map(|s| s.framebuffer);
        // The small planes' too: should they not have been darkened.
        let all = own.chain(self.direct.framebuffers());
        for framebuffer in all.chain(self.small_framebuffers()) {
            if let Err(error) = card.close_framebuffer(framebuffer) {
                crate::log!(Level::Debug, "{}: not closed: {error}", self.plan.name);
            }
        }
    }
}
