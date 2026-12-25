//! Windows growing in as they open and shrinking out as they close: how much
//! of each shows at a given time. Pure: the time is passed in, and nothing is
//! kept once it is done.

use std::time::Duration;

use layout::{MonitorKey, Rect, WindowId};

use crate::render::scene::Look;
use crate::server::WindowRef;

mod rings;
mod tint;
pub use rings::Ring;
use rings::Rings;
use tint::Tint;

/// The size a window opens from and closes to, against its own.
const SMALLEST: f32 = 0.9;

/// What a closing window was.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Gone {
    /// A client's: the server keeps what it last showed.
    Client(WindowRef),
    Demo {
        colour: u32,
        number: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Closing {
    pub gone: Gone,
    /// Where it was last drawn, among the monitors, and on which.
    pub rect: Rect,
    pub on: MonitorKey,
    pub fullscreen: bool,
    pub floating: bool,
    /// How much of it showed when it began closing.
    from: f32,
    /// How far the focus was at it: its shadow keeps that strength.
    pub lit: f32,
    started: Duration,
}

/// A window the focus is coming to or leaving: from how far it was lit to
/// how far it will be.
#[derive(Clone, Copy, Debug)]
struct Glow {
    window: WindowId,
    from: f32,
    to: f32,
    started: Duration,
}

impl Glow {
    fn at(&self, duration: Duration, now: Duration) -> f32 {
        self.from + (self.to - self.from) * eased(self.started, duration, now)
    }
}

#[derive(Debug)]
pub struct Fades {
    /// Of a whole fade; zero turns them off.
    pub duration: Duration,
    /// Of the focus moving from one window to another; zero switches at once.
    pub focus: Duration,
    /// Of the colours turning to others; zero likewise.
    pub colours: Duration,
    opening: Vec<(WindowId, Duration)>,
    closing: Vec<Closing>,
    glows: Vec<Glow>,
    /// Colours on their way to new ones.
    tint: Option<Tint>,
    rings: Rings,
}

impl Default for Fades {
    fn default() -> Self {
        Fades::new(Duration::from_millis(crate::config::FADE_MS))
    }
}

/// How far along a fade begun at `started` is: 0 to 1, fast at first.
pub fn eased(started: Duration, duration: Duration, now: Duration) -> f32 {
    if duration.is_zero() {
        return 1.0;
    }
    let t = now.saturating_sub(started).as_secs_f32() / duration.as_secs_f32();
    1.0 - (1.0 - t.min(1.0)).powi(3)
}

/// How large, against its own size, and how opaque a window is drawn of
/// which `shown` (0 to 1) shows.
pub fn look(shown: f32) -> (f32, f32) {
    let shown = shown.clamp(0.0, 1.0);
    (SMALLEST + (1.0 - SMALLEST) * shown, shown)
}

impl Fades {
    pub fn new(duration: Duration) -> Self {
        Fades {
            duration,
            focus: Duration::from_millis(crate::config::FOCUS_FADE_MS),
            colours: Duration::from_millis(crate::config::FOCUS_FADE_MS),
            glows: Vec::new(),
            tint: None,
            rings: Rings::default(),
            opening: Vec::new(),
            closing: Vec::new(),
        }
    }

    pub fn open(&mut self, window: WindowId, now: Duration) {
        self.opening.retain(|o| o.0 != window);
        self.opening.push((window, now));
    }

    /// The colours of `to` were asked for while `shown` was drawn.
    pub fn retint(&mut self, shown: &Look, to: &Look, now: Duration) {
        self.tint = Tint::between(shown, to, (now, self.colours));
    }

    /// `look` with its colours as they are drawn now.
    pub fn tinted(&self, look: Look, now: Duration) -> Look {
        self.tint.map_or(look, |tint| tint.on(look, now))
    }

    /// `look` as it is drawn now on the monitor of this connector: with the
    /// ring's colours that are its own.
    pub fn look_on(&self, look: Look, connector: &str, now: Duration) -> Look {
        self.rings.on(self.tinted(look, now), connector, now)
    }

    /// The monitors with ring colours of their own are these from now on, in
    /// `over` if at all.
    pub fn set_rings(&mut self, rings: Vec<Ring>, look: Look, (now, over): (Duration, Duration)) {
        let look = self.tinted(look, now);
        let shown = |rings: &Rings, connector: &str| {
            let look = rings.on(look, connector, now);
            [look.focus_ring, look.focus_ring_end]
        };
        self.rings.set(rings, shown, (now, over));
    }

    pub fn rings(&self) -> impl Iterator<Item = &Ring> {
        self.rings.all()
    }

    /// The focus went from one window to another.
    pub fn refocus(&mut self, from: Option<WindowId>, to: Option<WindowId>, now: Duration) {
        if self.focus.is_zero() {
            self.glows.clear();
            return;
        }
        let moves = [(from, 0.0), (to, 1.0)];
        for (window, goal) in moves.into_iter().filter_map(|(w, g)| Some((w?, g))) {
            let lit = self.lit(window, goal == 0.0, now);
            self.glows.retain(|g| g.window != window);
            self.glows.push(Glow {
                window,
                from: lit,
                to: goal,
                started: now,
            });
        }
    }

    /// Whatever the focus was doing at a window, it is there at once.
    pub fn forget_focus(&mut self, window: WindowId) {
        self.glows.retain(|g| g.window != window);
    }

    /// How far the focus is at a window, 0 to 1: all or nothing by whether it
    /// is `focused`, unless it is on its way.
    pub fn lit(&self, window: WindowId, focused: bool, now: Duration) -> f32 {
        let glow = self.glows.iter().find(|g| g.window == window);
        let rest = if focused { 1.0 } else { 0.0 };
        glow.map_or(rest, |g| g.at(self.focus, now))
    }

    /// Begins fading a window out from where it was drawn. One still
    /// opening goes from as far as it got.
    pub fn close(
        &mut self,
        window: WindowId,
        gone: Gone,
        (rect, fullscreen, floating, on): (Rect, bool, bool, MonitorKey),
        lit: f32,
        now: Duration,
    ) {
        let from = self.opening(window, now).unwrap_or(1.0);
        self.opening.retain(|o| o.0 != window);
        self.glows.retain(|g| g.window != window);
        self.closing.push(Closing {
            gone,
            rect,
            on,
            fullscreen,
            floating,
            from,
            lit,
            started: now,
        });
    }

    /// How much of an opening window shows; `None` when it isn't opening.
    pub fn opening(&self, window: WindowId, now: Duration) -> Option<f32> {
        let found = self.opening.iter().find(|o| o.0 == window)?;
        Some(eased(found.1, self.duration, now))
    }

    /// The closing windows, oldest first, and how much of each shows.
    pub fn closing(&self, now: Duration) -> impl Iterator<Item = (&Closing, f32)> {
        let duration = self.duration;
        let shown = move |c: &Closing| c.from * (1.0 - eased(c.started, duration, now));
        self.closing.iter().map(move |c| (c, shown(c)))
    }

    /// Ends the fades that are over by now; the client windows done closing
    /// are appended to `done`.
    pub fn settle(&mut self, now: Duration, done: &mut Vec<WindowRef>) {
        let duration = self.duration;
        let over = |started: Duration| now.saturating_sub(started) >= duration;
        self.opening.retain(|o| !over(o.1));
        let focus = self.focus;
        self.glows.retain(|g| now.saturating_sub(g.started) < focus);
        self.tint = self.tint.filter(|t| !t.is_done(now));
        self.rings.settle(now);
        self.closing.retain(|c| match (over(c.started), c.gone) {
            (true, Gone::Client(window)) => {
                done.push(window);
                false
            }
            (over, _) => !over,
        });
    }

    /// Ends every fade at once.
    pub fn clear(&mut self, done: &mut Vec<WindowRef>) {
        self.settle(Duration::MAX, done);
    }

    /// Whether anything fades.
    pub fn active(&self) -> bool {
        let windows = !self.opening.is_empty() || !self.closing.is_empty();
        windows || !self.glows.is_empty() || self.tint.is_some() || self.rings.turning()
    }
}

#[cfg(test)]
mod tests;
