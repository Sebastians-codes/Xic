//! Displays switched off and lit again: with no picture on its way a dark
//! one's whole way is let go, as if it were unplugged, and its next picture
//! sets the mode.

use super::{Drm, RETRY};
use crate::backend::drm::uapi;
use crate::log::Level;

/// How a display is with being lit or dark.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Power {
    Lit,
    /// It was dark until now.
    Relit,
    /// It goes dark once what is on its way was shown.
    Fading,
    Dark,
    /// The kernel will not have it dark.
    Refused,
}

impl Drm {
    /// Has monitor `number` lit or dark. Asked every turn; done once.
    pub fn power(&mut self, number: u32, lit: bool) -> Power {
        let paused = self.paused();
        let Some(screen) = self.screens.iter_mut().find(|s| s.number == number) else {
            return Power::Lit;
        };
        if lit {
            // What was found on it while it was to be dark counted for nothing.
            if screen.flips.asleep() {
                self.owed.lit(self.clock.now());
            }
            if !screen.flips.wake() {
                return Power::Lit;
            }
            crate::log!(Level::Info, "{}: lit again", screen.plan.name);
            screen.vrr.resume();
            screen.tint.doubt();
            screen.resume_small();
            screen.tearing.resume();
            screen.want = true;
            return Power::Relit;
        }
        screen.flips.sleep();
        if screen.flips.dark() {
            return Power::Dark;
        }
        // While the display is another's, that one says what it shows.
        if paused || screen.flips.in_flight() || screen.flips.awaits_gpu() {
            return Power::Fading;
        }
        let flags = uapi::ATOMIC_ALLOW_MODESET | uapi::ATOMIC_NONBLOCK;
        match self.card.commit(&screen.plan.pipe.off(), flags, 0) {
            Ok(()) => {
                crate::log!(Level::Info, "{}: dark", screen.plan.name);
                screen.flips.gone_dark();
                Power::Dark
            }
            // Another display's change is under way, or ours was just taken.
            Err(e) if matches!(e.raw_os_error(), Some(libc::EBUSY | libc::EACCES)) => {
                self.retry = Some(self.clock.now().saturating_add(RETRY));
                Power::Fading
            }
            Err(error) => {
                crate::log!(Level::Warn, "{}: stays lit: {error}", screen.plan.name);
                screen.flips.wake();
                screen.want = true;
                Power::Refused
            }
        }
    }
}
