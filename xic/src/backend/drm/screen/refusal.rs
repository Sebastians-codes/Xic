//! A commit the kernel would not take: all of it goes to the log, and the
//! next one sets the mode on a way cleared of whatever else is on the card.

use std::io;

use super::Screen;
use crate::backend::drm::atomic::{Pipe, Request};
use crate::backend::drm::card::Card;
use crate::backend::drm::{choose, plan, uapi};
use crate::log::Level;

/// The flags of a commit, by name.
pub(in crate::backend::drm) fn named(flags: u32) -> String {
    let names = [
        (uapi::PAGE_FLIP_EVENT, "PAGE_FLIP_EVENT"),
        (uapi::PAGE_FLIP_ASYNC, "PAGE_FLIP_ASYNC"),
        (uapi::ATOMIC_TEST_ONLY, "TEST_ONLY"),
        (uapi::ATOMIC_NONBLOCK, "NONBLOCK"),
        (uapi::ATOMIC_ALLOW_MODESET, "ALLOW_MODESET"),
    ];
    let set = names.iter().filter(|(flag, _)| flags & flag != 0);
    set.map(|n| n.1).collect::<Vec<_>>().join("|")
}

impl Screen {
    /// Which display this is and what its way is made of.
    pub(in crate::backend::drm) fn way(&self) -> String {
        let (plan, pipe) = (&self.plan, &self.plan.pipe);
        format!(
            "monitor {} on {} (connector {}, CRTC {}, plane {}, {}x{}@{:.3})",
            self.number,
            plan.name,
            pipe.connector,
            pipe.crtc,
            pipe.plane,
            self.size.w,
            self.size.h,
            choose::millihertz(&plan.mode) as f64 / 1000.0
        )
    }

    /// The kernel answered `error` to `request`; `setting` says it was a
    /// mode set. `kept` are the ways of the other displays already set.
    pub(super) fn refusal(
        &mut self,
        card: &Card,
        kept: &[Pipe],
        request: &Request,
        (setting, flags): (bool, u32),
        error: &io::Error,
    ) {
        let what = if setting { "a mode set" } else { "a flip" };
        crate::log!(
            Level::Error,
            "{}: {what} was refused: {error}; flags {}; request {request}",
            self.way(),
            named(flags)
        );
        self.flips.refused();
        self.vrr.refused();
        // Tried again when the flips let go, not at once.
        (self.want, self.refused) = (true, false);
        if setting {
            self.flips.darkened();
            clear(card, kept);
        }
    }
}

/// Darkens everything but the `kept` ways, so that the next mode set starts
/// from nothing; at once, and telling of no flip.
fn clear(card: &Card, kept: &[Pipe]) {
    let others = match plan::others(card, kept) {
        Ok(others) => others,
        Err(error) => {
            crate::log!(Level::Warn, "what is lit cannot be read: {error}");
            return;
        }
    };
    let request = Request::dark(&others);
    if request.is_empty() {
        return;
    }
    if let Err(error) = card.commit(&request, uapi::ATOMIC_ALLOW_MODESET, 0) {
        crate::log!(
            Level::Error,
            "darkening was refused: {error}; request {request}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_named_as_the_kernel_calls_them() {
        let flags = uapi::PAGE_FLIP_EVENT | uapi::ATOMIC_NONBLOCK | uapi::ATOMIC_ALLOW_MODESET;
        assert_eq!(named(flags), "PAGE_FLIP_EVENT|NONBLOCK|ALLOW_MODESET");
        assert_eq!(named(0), "");
    }
}
