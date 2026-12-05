//! Whether a display's refresh rate follows the pictures shown on it (VRR):
//! what is wanted, what the display was last told, and what the kernel
//! refused of it. Pure.

use crate::config::Vrr as Mode;

/// How many commits with it on the kernel may refuse before it is left off:
/// one fewer than would end the display.
const REFUSALS: u8 = 2;

#[derive(Debug, Default)]
pub struct Vrr {
    /// The display can do it.
    capable: bool,
    wanted: bool,
    /// As the last commit that went through left it.
    on: bool,
    refusals: u8,
}

impl Vrr {
    pub fn of(capable: bool) -> Self {
        Vrr {
            capable,
            ..Vrr::default()
        }
    }

    /// Notes what the next picture asks for: `fullscreen` says a client's
    /// fullscreen window covers the monitor in it.
    pub fn want(&mut self, mode: Mode, fullscreen: bool) {
        let asked = match mode {
            Mode::Off => false,
            Mode::OnDemand => fullscreen,
            Mode::Always => true,
        };
        self.wanted = asked && self.capable && self.refusals < REFUSALS;
    }

    /// What the next mode set gives the display.
    pub fn wanted(&self) -> bool {
        self.wanted
    }

    /// What a flip has to tell the display, if anything.
    pub fn change(&self) -> Option<bool> {
        (self.wanted != self.on).then_some(self.wanted)
    }

    /// Whether it is on, as the picture last committed is shown.
    pub fn on(&self) -> bool {
        self.on
    }

    /// A commit telling the display what is wanted went through; true if that
    /// changed it.
    pub fn committed(&mut self) -> bool {
        if self.wanted {
            self.refusals = 0;
        }
        std::mem::replace(&mut self.on, self.wanted) != self.wanted
    }

    /// The display was told to keep its fixed rate, outside of a picture.
    pub fn fixed(&mut self) {
        self.on = false;
    }

    /// The kernel refused a commit. Any made while it is wanted counts, not
    /// only the one turning it on: which of its properties was refused the
    /// kernel does not say.
    pub fn refused(&mut self) {
        if self.wanted {
            self.refusals = self.refusals.saturating_add(1);
            self.wanted = self.refusals < REFUSALS;
        }
    }

    /// The display is ours again, in whatever state another left it: it is
    /// tried anew.
    pub fn resume(&mut self) {
        self.refusals = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wants for a picture and commits it.
    fn shown(vrr: &mut Vrr, mode: Mode, fullscreen: bool) -> bool {
        vrr.want(mode, fullscreen);
        vrr.committed();
        vrr.on()
    }

    #[test]
    fn accepts_it_on_demand_only_while_a_fullscreen_window_is_shown() {
        let mut vrr = Vrr::of(true);
        assert!(!shown(&mut vrr, Mode::OnDemand, false));
        vrr.want(Mode::OnDemand, true);
        assert_eq!(vrr.change(), Some(true));
        assert!(!vrr.on(), "not before a commit tells the display");
        assert!(vrr.committed());
        assert_eq!(vrr.change(), None);
        assert!(!vrr.committed(), "nothing changed again");
        vrr.want(Mode::OnDemand, false);
        assert_eq!(vrr.change(), Some(false));
        assert!(vrr.committed() && !vrr.on());
    }

    #[test]
    fn a_display_given_its_fixed_rate_is_told_again_to_vary_it() {
        let mut vrr = Vrr::of(true);
        assert!(shown(&mut vrr, Mode::Always, false));
        vrr.fixed();
        assert!(!vrr.on());
        assert_eq!(vrr.change(), Some(true));
    }

    #[test]
    fn always_and_off_do_not_ask_what_is_shown() {
        let mut vrr = Vrr::of(true);
        assert!(shown(&mut vrr, Mode::Always, false));
        assert!(shown(&mut vrr, Mode::Always, true));
        assert!(!shown(&mut vrr, Mode::Off, true));
    }

    #[test]
    fn rejects_it_on_a_display_that_cannot() {
        let mut vrr = Vrr::of(false);
        assert!(!shown(&mut vrr, Mode::Always, true));
        assert!(!shown(&mut vrr, Mode::OnDemand, true));
        assert_eq!(vrr.change(), None);
    }

    #[test]
    fn rejects_it_once_the_kernel_refused_it_twice_until_the_display_is_ours_anew() {
        let mut vrr = Vrr::of(true);
        vrr.want(Mode::Always, false);
        vrr.refused();
        assert!(vrr.wanted(), "what refused it may pass");
        vrr.refused();
        assert!(!vrr.wanted());
        assert!(!shown(&mut vrr, Mode::Always, false));
        vrr.resume();
        assert!(shown(&mut vrr, Mode::Always, false));
    }

    #[test]
    fn a_refusal_without_it_and_a_commit_with_it_count_nothing() {
        let mut vrr = Vrr::of(true);
        vrr.refused();
        vrr.refused();
        assert!(shown(&mut vrr, Mode::Always, false));
        vrr.refused();
        assert!(shown(&mut vrr, Mode::Always, false));
        vrr.refused();
        assert!(vrr.wanted(), "the one before was forgotten");
    }
}
