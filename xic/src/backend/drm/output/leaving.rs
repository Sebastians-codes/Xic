//! Letting the card go at the end, so that the console takes over displays
//! that are lit. Removing a framebuffer that is on screen turns its display
//! off, and a display the console then has to light again by a commit that
//! blocks is what hung exits: NVIDIA's flip events come through a thread that
//! a display being looked at anew can stall, and each head then costs 3 s.
//! So nothing here darkens a display or blocks in the kernel: what is on
//! screen is closed rather than removed, and a connected display we did not
//! show on is lit, black, by a commit of our own that does not block.

use std::os::fd::AsFd;
use std::time::{Duration, Instant};

use layout::Size;

use super::Drm;
use crate::backend::drm::dumb::Dumb;
use crate::backend::drm::plan::{self, Plan};
use crate::backend::drm::{XRGB8888, events, uapi};
use crate::backend::poll::PollSet;
use crate::log::Level;

/// The longest the kernel is waited for to say a commit is done.
const PATIENCE: Duration = Duration::from_millis(500);
/// After a display was lit anew, for the driver to have looked at it: what it
/// finds must not meet the console's own commit.
const SETTLE: Duration = Duration::from_millis(300);
/// What the flips of displays lit only to be left carry.
const LIT: u64 = u64::MAX;

/// Of `found`, the displays that none of `shown`, by connector, shows on.
fn dark(found: Vec<Plan>, shown: &[u32]) -> Vec<Plan> {
    let unshown = |p: &Plan| !shown.contains(&p.pipe.connector);
    found.into_iter().filter(unshown).collect()
}

impl Drm {
    /// Gives up the card's displays for good, lit as they are.
    pub(super) fn let_go(&mut self) {
        let began = Instant::now();
        crate::log!(Level::Info, "letting the display go");
        if let Err(error) = self.gpu.renderer.finish() {
            crate::log!(Level::Warn, "Vulkan: {error}");
        }
        if !self.paused() {
            self.hear(0);
            self.quiet();
            self.light_the_dark();
        }
        for screen in std::mem::take(&mut self.screens) {
            screen.leave_lit(&self.card);
            // Nothing to do about failures while going away: closing the
            // card frees all of it.
            let _ = screen.remove(&mut self.gpu, &self.card);
        }
        if self.terminal.is_some() {
            let _ = self.card.master(false);
            crate::backend::drm::vt::mind_card(-1);
        }
        let took = began.elapsed().as_millis();
        crate::log!(Level::Info, "the display is let go, after {took} ms");
        // Only now: the console shows itself once nobody holds the display.
        self.terminal = None;
        crate::log!(Level::Info, "done with the terminal");
    }

    /// Has each screen give up what the console would not: the cursor, a
    /// varying refresh rate and warm colours.
    pub(super) fn quiet(&mut self) {
        for screen in &mut self.screens {
            screen.quiet(&self.card);
        }
        self.hear(0);
    }

    /// Waits, not for long, until no commit of ours is under way, nor `lit`
    /// of those that light displays to be left.
    pub(super) fn hear(&mut self, mut lit: usize) {
        let end = Instant::now() + PATIENCE;
        let mut buffer = [0; 1024];
        let mut polled = PollSet::default();
        while lit > 0 || self.screens.iter().any(|s| s.flips.in_flight()) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                crate::log!(Level::Warn, "a flip was not heard of in time");
                return;
            }
            polled.clear();
            polled.watch(self.card.as_fd(), false);
            let read = polled
                .wait(Some(left))
                .and_then(|_| self.card.read(&mut buffer));
            let Ok(read) = read else {
                return;
            };
            for flip in events::flips(read) {
                if flip.token == LIT {
                    lit = lit.saturating_sub(1);
                    continue;
                }
                let (number, picture) = ((flip.token >> 32) as u32, flip.token as u32);
                let mut screens = self.screens.iter_mut();
                if let Some(screen) = screens.find(|s| s.number == number) {
                    screen.flips.flipped(picture);
                }
            }
        }
    }

    /// Lights black every connected display we do not show on.
    fn light_the_dark(&mut self) {
        let kept: Vec<_> = self.screens.iter().map(|s| s.plan.feed).collect();
        // One we switched off is as dark to the console as any.
        let shown = self.screens.iter().filter(|s| !s.flips.dark());
        let shown: Vec<u32> = shown.map(|s| s.plan.pipe.connector).collect();
        let found = match plan::plans(&self.card, None, &kept, &self.wanted, false) {
            Ok((_, found)) => dark(found, &shown),
            Err(error) => {
                crate::log!(Level::Warn, "the dark displays cannot be found: {error}");
                return;
            }
        };
        let lit: Vec<Dumb> = found.iter().filter_map(|p| self.light(p)).collect();
        if lit.is_empty() {
            return;
        }
        self.hear(lit.len());
        std::thread::sleep(SETTLE);
        lit.into_iter().for_each(|buffer| buffer.leave(&self.card));
    }

    /// Lights one display black, by a commit that does not block.
    fn light(&self, plan: &Plan) -> Option<Dumb> {
        let size = Size {
            w: plan.mode.hdisplay.into(),
            h: plan.mode.vdisplay.into(),
        };
        let whole = (size.w as u32, size.h as u32);
        let flags = uapi::PAGE_FLIP_EVENT | uapi::ATOMIC_NONBLOCK | uapi::ATOMIC_ALLOW_MODESET;
        // The kernel gives its buffers zeroed: black.
        let lit = Dumb::new(&self.card, whole, XRGB8888).and_then(|buffer| {
            let committed = self.card.create_blob(&plan.mode.bytes()).and_then(|mode| {
                let way = &plan.pipe;
                let mut request = way.modeset(mode, whole, buffer.framebuffer, None, &[]);
                way.tint(&mut request, 0);
                let committed = self.card.commit(&request, flags, LIT);
                let _ = self.card.destroy_blob(mode);
                committed
            });
            match committed {
                Ok(()) => Ok(buffer),
                Err(error) => {
                    buffer.remove(&self.card);
                    Err(error)
                }
            }
        });
        match lit {
            Ok(buffer) => {
                crate::log!(Level::Info, "{}: lit black for the console", plan.name);
                Some(buffer)
            }
            Err(error) => {
                crate::log!(Level::Warn, "{}: left dark: {error}", plan.name);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests;
