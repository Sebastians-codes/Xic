//! Game mode (SPEC.md, Game mode): whether a game is being played, and what
//! is quieted for it. Nothing here is kept: it follows from the windows as
//! they are, so a restart or a crash leaves nothing to put back.

pub mod pace;

use std::time::Duration;

use layout::WindowId;

/// How long a game stays the one being played after the focus left it, so
/// that a glance elsewhere switches nothing.
pub const GRACE: Duration = Duration::from_secs(3);

/// The file in `$XDG_RUNTIME_DIR` whose lock tells builds of a game; the
/// cargo wrapper in the repository's dotfiles reads it.
pub const LOCK_FILE: &str = "xic-game";

/// A setting of game mode and its new value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tune {
    On(bool),
    Notifications(bool),
    NightLight(bool),
    Builds(bool),
}

/// The settings: all of it, and each thing it quiets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    pub on: bool,
    pub notifications: bool,
    pub night_light: bool,
    pub builds: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            on: true,
            notifications: true,
            night_light: true,
            builds: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Played {
    window: WindowId,
    /// The focus left it: when that counts.
    until: Option<Duration>,
}

#[derive(Debug, Default)]
pub struct Game {
    pub set: Settings,
    played: Option<Played>,
}

impl Game {
    /// Takes in that `focused` is the fullscreen game with the focus, if one
    /// is, and `open` whether the one played still has its window.
    pub fn follow(&mut self, focused: Option<WindowId>, open: bool, now: Duration) {
        self.played = match (focused, self.played) {
            (Some(window), _) => Some(Played {
                window,
                until: None,
            }),
            (None, Some(played)) if open => {
                let until = played.until.unwrap_or(now + GRACE);
                (now < until).then_some(Played {
                    until: Some(until),
                    ..played
                })
            }
            _ => None,
        };
    }

    /// The window of the game being played.
    pub fn window(&self) -> Option<WindowId> {
        self.played.map(|p| p.window)
    }

    /// When the game being played stops being so by time alone.
    pub fn due(&self) -> Option<Duration> {
        self.played.and_then(|p| p.until)
    }

    fn quiets(&self, part: bool) -> bool {
        self.played.is_some() && self.set.on && part
    }

    /// Whether notifications are to stay quiet.
    pub fn notifications(&self) -> bool {
        self.quiets(self.set.notifications)
    }

    /// Whether the night light is to be off.
    pub fn night_light(&self) -> bool {
        self.quiets(self.set.night_light)
    }

    /// Whether builds are to hold back.
    pub fn builds(&self) -> bool {
        self.quiets(self.set.builds)
    }

    pub fn tune(&mut self, tune: Tune) {
        match tune {
            Tune::On(on) => self.set.on = on,
            Tune::Notifications(on) => self.set.notifications = on,
            Tune::NightLight(on) => self.set.night_light = on,
            Tune::Builds(on) => self.set.builds = on,
        }
    }
}
