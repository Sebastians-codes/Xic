//! The overview's input: while it shows, its monitor's windows are drawn
//! small, so keys, the wheel and clicks there are its own and no client's.
//! What is drawn where is the layout's.

use layout::{Action, Horizontal, Point, Vertical};

use super::Desktop;
use crate::input::bindings::{Command, Spawn, key};
use crate::input::keyboard;

const LEFT_BUTTON: u32 = 0x110;

/// What a key does in the overview with nothing or `Mod` held.
fn plain(code: u32) -> Option<Action> {
    Some(match code {
        key::H | key::LEFT => Action::FocusColumn(Horizontal::Left),
        key::L | key::RIGHT => Action::FocusColumn(Horizontal::Right),
        key::K | key::UP => Action::OverviewFocus(Vertical::Up),
        key::J | key::DOWN => Action::OverviewFocus(Vertical::Down),
        key::ENTER | key::ESC => Action::Overview(false),
        _ => return None,
    })
}

impl Desktop {
    /// The connector of the monitor whose overview is to be told what of it
    /// is free.
    pub fn overview_wants_room(&self) -> Option<&str> {
        self.layout.overview_wants_room()
    }

    pub fn set_overview_room(&mut self, room: layout::Rect) {
        self.layout.set_overview_room(room);
    }

    /// Whether what a point's monitor shows is drawn small, wholly or on the
    /// way there or back.
    pub fn zoomed_at(&self, at: Point) -> bool {
        let monitor = self.monitors.at(at);
        monitor.is_some_and(|m| self.layout.overview_progress(m.name()).is_some())
    }

    /// Takes a key while the overview is open; whether it was taken.
    pub(super) fn overview_key(&mut self, code: u32) -> bool {
        if !self.layout.overview_open() || self.locked || keyboard::is_modifier(code) {
            return false;
        }
        let held = self.held;
        let command = self.bound(code);
        let action = match command {
            // A bare key, which no bind has.
            None if !held.ctrl && !held.alt && !held.shift => plain(code),
            None => None,
            // `Mod+J` and `K` go on past the column, as without `Mod`.
            Some(Command::Layout(Action::FocusWindow(to))) => Some(Action::OverviewFocus(to)),
            // What opens something closes the overview first: it takes the
            // keyboard, or a place on the strip.
            Some(Command::Switch(_) | Command::Spawn(Spawn::Terminal | Spawn::Pulse))
            | Some(Command::Spawn(Spawn::Launcher | Spawn::PowerMenu))
            | Some(Command::Spawn(Spawn::WallpaperPicker | Spawn::Copies)) => {
                self.apply(Action::Overview(false));
                return false;
            }
            Some(_) => return false,
        };
        // Another monitor's keys are its apps'.
        let focused = self.focused_monitor();
        if focused.is_none_or(|m| self.layout.overview_progress(m.name()).is_none()) {
            return false;
        }
        self.swallow(code);
        if let Some(action) = action {
            let command = Command::Layout(action);
            if super::keys::repeats(&command) {
                self.repeat.start(code, command.clone(), self.now);
            }
            self.run(command);
        }
        true
    }

    /// Takes a button while the pointer is over windows drawn small; whether
    /// it was taken. A left click goes to the window under it, or nowhere,
    /// and leaves.
    pub(super) fn overview_button(&mut self, code: u32, pressed: bool) -> bool {
        if !pressed {
            let at = self.overview_pressed.iter().position(|&c| c == code);
            let Some(at) = at else {
                return false;
            };
            self.overview_pressed.swap_remove(at);
            if code == LEFT_BUTTON && self.layout.overview_open() {
                self.overview_click();
            }
            return true;
        }
        // A release that never came is waited for no longer.
        self.overview_pressed.retain(|&c| c != code);
        let zoomed = self.pointer.is_some_and(|at| self.zoomed_at(at));
        // What lies over the windows is drawn as ever.
        if !zoomed || self.on_popup || self.locked {
            return false;
        }
        // A left press on a window may carry it off; anything else is a
        // click or nothing.
        if code == LEFT_BUTTON && self.layout.overview_open() && self.grab_small(code) {
            return true;
        }
        self.overview_pressed.push(code);
        true
    }

    /// The window the overview draws under a point.
    pub(super) fn overview_window(&self, at: Point) -> Option<layout::WindowId> {
        let (ws, at) = self.layout.overview_hit(at)?;
        self.layout.window_drawn_at(ws, at)
    }

    pub(super) fn overview_click(&mut self) {
        let Some(at) = self.pointer.filter(|&at| self.zoomed_at(at)) else {
            return;
        };
        let picked = self.overview_window(at);
        if let Some(window) = picked {
            self.apply(Action::Activate(window));
        }
        self.apply(Action::Overview(false));
        if picked.is_some() {
            self.bring_pointer();
        }
    }

    /// The wheel over the overview scrolls it; whether it did.
    pub(super) fn overview_wheel(&mut self, down: bool) -> bool {
        let zoomed = self.pointer.is_some_and(|at| self.zoomed_at(at));
        if zoomed && self.layout.overview_open() && !self.locked {
            let to = if down { Vertical::Down } else { Vertical::Up };
            self.apply(Action::OverviewScroll(to));
        }
        zoomed
    }
}
