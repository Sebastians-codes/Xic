//! Windows growing in as they open and shrinking out as they close: how much
//! of each shows at a given time. Pure: the time is passed in, and nothing is
//! kept once it is done.

use std::time::Duration;

use layout::{MonitorKey, Rect, WindowId};

use crate::server::WindowRef;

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
    /// How much of it showed when it began closing.
    from: f32,
    started: Duration,
}

#[derive(Debug)]
pub struct Fades {
    /// Of a whole fade; zero turns them off.
    pub duration: Duration,
    opening: Vec<(WindowId, Duration)>,
    closing: Vec<Closing>,
}

impl Default for Fades {
    fn default() -> Self {
        Fades::new(Duration::from_millis(crate::config::FADE_MS))
    }
}

/// How far along a fade begun at `started` is: 0 to 1, fast at first.
fn eased(started: Duration, duration: Duration, now: Duration) -> f32 {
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
            opening: Vec::new(),
            closing: Vec::new(),
        }
    }

    pub fn open(&mut self, window: WindowId, now: Duration) {
        self.opening.retain(|o| o.0 != window);
        self.opening.push((window, now));
    }

    /// Begins fading a window out from where it was drawn. One still
    /// opening goes from as far as it got.
    pub fn close(
        &mut self,
        window: WindowId,
        gone: Gone,
        (rect, fullscreen, on): (Rect, bool, MonitorKey),
        now: Duration,
    ) {
        let from = self.opening(window, now).unwrap_or(1.0);
        self.opening.retain(|o| o.0 != window);
        self.closing.push(Closing {
            gone,
            rect,
            on,
            fullscreen,
            from,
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
        !self.opening.is_empty() || !self.closing.is_empty()
    }
}

#[cfg(test)]
mod tests;
