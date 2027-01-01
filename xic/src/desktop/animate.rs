//! The desktop's side of animation: windows begin growing in as they open
//! and shrinking out as they close, and what was kept of a closed client
//! window is let go once it is gone from sight.

use std::time::Duration;

use layout::{Placement, Tune, WindowId};

use super::Desktop;
use super::fades::{Gone, Ring};
use super::monitors::Monitor;
use crate::config;
use crate::render::scene::{Look, Own, Paint};
use crate::server::{Order, WindowRef};

/// A client that waited for a frame this recently is taken to be drawing: a
/// few frames at the slowest video rates.
const DRAWING: Duration = Duration::from_millis(100);

/// What was still to be shown.
pub struct Aside(bool, Option<Duration>, bool);

impl Desktop {
    /// How a window is painted: a client's shows what it drew, a demo
    /// window its colour and number.
    pub(super) fn paint(&self, window: WindowId, own: &impl Fn(WindowRef) -> Own) -> Paint {
        if let Some(client) = self.clients.of(window) {
            return Paint::Client(own(client));
        }
        let found = self.numbers.iter().find(|&&(w, _)| w == window);
        let number = found.map_or(0, |&(_, n)| n);
        let index = number.saturating_sub(1) as usize % config::DEMO_COLOURS.len();
        Paint::Demo {
            colour: config::DEMO_COLOURS[index],
            number,
        }
    }

    /// Whether something is moving, so that frames are needed without input.
    pub fn animating(&self) -> bool {
        self.layout.animating()
            || self.fades.active()
            || self.grab.wants_frame()
            || self.picking.animating()
            || self.shown.coming()
            || self.server_moves
    }

    /// How long popups, which are the server's, take to come and go; nothing
    /// if they do so at once.
    pub fn popup_fade(&self) -> Duration {
        match self.animate {
            true => self.fades.duration.mul_f32(config::POPUP_FADE),
            false => Duration::ZERO,
        }
    }

    /// Whether some do so now, or what covers a locked screen does.
    pub fn heed_moves(&mut self, moving: bool) {
        self.server_moves = moving;
    }

    /// Whether windows grow in, shrink out and slide.
    pub fn animations(&self) -> bool {
        self.animate
    }

    /// Colours that were set fade over from those `shown`, where one of
    /// them is another than `before`.
    pub(super) fn recoloured(&mut self, before: &Look, shown: &Look) {
        let colours = |l: &Look| [l.focus_ring, l.focus_ring_end, l.shadow.colour];
        if colours(before) != colours(&self.look) && self.animate && !self.locked {
            self.fades.retint(shown, &self.look, self.now);
        }
    }

    /// What a monitor is drawn with now: no blur where nothing draws it.
    pub(super) fn look_on(&self, monitor: &Monitor) -> Look {
        let connector = monitor.connector();
        let mut look = self.fades.look_on(self.look, connector, self.now);
        look.blur.on &= self.blur_drawn;
        look
    }

    /// The rings of these monitors have colours of their own, and no others.
    pub(super) fn set_rings(&mut self, rings: Vec<Ring>) {
        let over = match self.animate && !self.locked {
            true => self.fades.colours,
            false => Duration::ZERO,
        };
        self.fades.set_rings(rings, self.look, (self.now, over));
    }

    pub(super) fn fade_in(&mut self, window: WindowId) {
        if self.animate && !self.locked {
            self.fades.open(window, self.now);
        }
    }

    /// Whether the focus being at a window or not changes anything seen: it
    /// is in sight, not fullscreen, and has a ring or a shadow that differs.
    pub(super) fn glows(&self, window: WindowId) -> bool {
        let placement = self.layout.placement(window);
        if !placement.is_some_and(|p| p.on_screen && !p.fullscreen) {
            return false;
        }
        let look = &self.look;
        let ring = match self.paint(window, &|_| Own::default()) {
            Paint::Client(_) => look.client_ring_width,
            Paint::Demo { .. } => look.focus_ring_width,
        };
        let shadow = look.shadow;
        ring > 0 || shadow.on && shadow.strength != shadow.inactive
    }

    /// Ring and shadow move to the newly focused window over a moment. `from`
    /// had the focus, and `shown` says whether that could be seen then.
    pub(super) fn glide_focus(&mut self, from: Option<WindowId>, shown: bool) {
        let to = self.layout.focus();
        if from == to || !self.animate || self.locked {
            return;
        }
        let left = from.filter(|&w| shown && self.layout.placement(w).is_some());
        let come = to.filter(|&w| self.glows(w));
        for window in [from, to].into_iter().flatten() {
            if Some(window) != left && Some(window) != come {
                self.fades.forget_focus(window);
            }
        }
        self.fades.refocus(left, come, self.now);
    }

    /// A window is about to close: it shrinks out from where it is drawn, if
    /// it is in sight. Otherwise what was kept of a client's goes at once.
    pub(super) fn fade_out(&mut self, window: WindowId, client: Option<WindowRef>) {
        let placement = self.layout.placement(window).filter(|p| p.on_screen);
        let drawn = self.layout.drawn(window);
        let gone = match (client, self.paint(window, &|_| Own::default())) {
            (Some(client), _) => Gone::Client(client),
            (None, Paint::Demo { colour, number }) => Gone::Demo { colour, number },
            (None, Paint::Client(_)) => return,
        };
        match (placement, drawn) {
            (Some(placement), Some(drawn)) if self.animate && !self.locked => {
                let Placement {
                    fullscreen,
                    floating,
                    monitor,
                    ..
                } = placement;
                let place = (drawn, fullscreen, floating, monitor);
                let focused = self.layout.focus() == Some(window);
                let lit = self.fades.lit(window, focused, self.now);
                self.fades.close(window, gone, place, lit, self.now);
                if let Some(client) = client.filter(|_| !fullscreen) {
                    self.clients.bars.closed(client, true);
                }
            }
            _ => self.forget(gone),
        }
    }

    fn forget(&mut self, gone: Gone) {
        if let Gone::Client(window) = gone {
            self.clients.bars.closed(window, false);
            self.order(Order::Forget(window));
        }
    }

    /// Ends the fades that are over; what they kept goes.
    pub(super) fn settle_fades(&mut self) {
        let mut done = Vec::new();
        self.fades.settle(self.now, &mut done);
        for window in done {
            self.clients.bars.forgotten(window);
            self.order(Order::Forget(window));
        }
    }

    /// A frame of something moving is due on monitor `number`. Its picture waits for what
    /// clients commit, at most half a refresh: the host's frame callback lets
    /// one picture go per refresh, and one made at once would leave theirs,
    /// committed meanwhile, for the refresh after.
    /// Only while some client may draw, one with a window or one that
    /// lately waited for a frame: otherwise there is nothing to wait for.
    pub(super) fn hold_frame(&mut self, number: u32) {
        let lately = self
            .drawn_at
            .is_some_and(|at| self.now.saturating_sub(at) < DRAWING);
        let drawing = lately || self.clients.any();
        if self.animating() && drawing && !self.picking() {
            let monitor = self.monitors.get(number);
            let monitor = monitor.unwrap_or_else(|| self.monitors.own());
            let millihertz = u64::from(monitor.refresh().max(1).unsigned_abs());
            let refresh = Duration::from_nanos(1_000_000_000_000 / millihertz);
            // One picture is held for all: a slower monitor's frame does not
            // put off a faster one's.
            let until = self.now + refresh / 2;
            self.frame_hold = Some(self.frame_hold.map_or(until, |held| held.min(until)));
        }
    }

    /// Notes that the picture taken could not be shown after all.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }

    /// Before composing a picture no monitor is shown, which therefore shows
    /// nothing of what changed: what to hand to [`Self::look_back`] after.
    pub fn look_aside(&self) -> Aside {
        Aside(self.dirty, self.frame_hold, self.swipes.drawn)
    }

    pub fn look_back(&mut self, Aside(dirty, hold, drawn): Aside) {
        (self.dirty, self.frame_hold, self.swipes.drawn) = (dirty, hold, drawn);
    }

    /// Clients wait to draw their next frames: they draw.
    pub fn clients_drew(&mut self) {
        self.drawn_at = Some(self.now);
    }

    /// Whether the next picture waits for clients.
    pub fn frame_held(&self) -> bool {
        self.frame_hold.is_some()
    }

    /// Turns animations on or off; off, whatever moves is where it rests.
    pub(super) fn set_animations(&mut self, on: bool) {
        self.animate = on;
        if !on {
            let mut done = Vec::new();
            self.fades.clear(&mut done);
            for window in done {
                self.clients.bars.forgotten(window);
                self.order(Order::Forget(window));
            }
        }
        self.apply(layout::Action::Tune(Tune::AnimateWindows(on)));
    }
}

#[cfg(test)]
mod tests;
