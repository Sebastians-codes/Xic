//! A screen's part in letting the card go: see `output/leaving.rs`.

use super::Screen;
use crate::backend::drm::atomic::Request;
use crate::backend::drm::card::Card;
use crate::backend::drm::flips::Source;
use crate::backend::drm::uapi;
use crate::log::Level;

impl Screen {
    /// Darkens the cursor plane and fixes the refresh rate, by a commit that
    /// does not block.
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
            }
            Err(error) => {
                crate::log!(Level::Debug, "{}: left as it is: {error}", self.plan.name);
            }
        }
    }

    /// What `quiet` has to say.
    fn quieting(&self) -> Request {
        let mut request = Request::default();
        if self.has_cursor() {
            self.plan.pipe.cursor(&mut request, None);
        }
        if self.vrr.on() {
            self.plan.pipe.vary(&mut request, false);
        }
        request
    }

    /// Closes the framebuffers that may be on screen: they stay there until
    /// something replaces them, and no display goes dark for their going.
    pub(in crate::backend::drm) fn leave_lit(&self, card: &Card) {
        let own = self.scanout.iter().map(|s| s.framebuffer);
        // The cursor's too: should its plane not have been darkened.
        let all = own.chain(self.direct.framebuffers());
        for framebuffer in all.chain(self.cursor_framebuffers()) {
            if let Err(error) = card.close_framebuffer(framebuffer) {
                crate::log!(Level::Debug, "{}: not closed: {error}", self.plan.name);
            }
        }
    }
}
