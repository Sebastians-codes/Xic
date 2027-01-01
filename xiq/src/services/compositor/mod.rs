//! Compositor backends: live workspace + focused-window state for the bar,
//! and the actions the bar can request (focus a workspace).
//!
//! The bar only ever sees the neutral [`CompState`]; which compositor produced
//! it is decided once at startup: xic if its shell protocol is among the
//! Wayland globals, else by [`detect`] from the environment (`NIRI_SOCKET` /
//! `HYPRLAND_INSTANCE_SIGNATURE`). No configuration needed.
//!
//! Each backend exposes one non-blocking fd that the main `poll()` loop
//! watches next to the Wayland socket, so idle CPU stays ~0: we only wake when
//! the compositor actually pushes an event.

pub mod hyprland;
pub mod opens;
pub mod niri;
pub mod niri_outputs;
pub mod xic;

use crate::config::border::{Line, Run};
use crate::config::Rgba;
use std::io;
use std::os::fd::RawFd;
use std::time::Instant;

use wayland_client::protocol::wl_surface::WlSurface;

/// A workspace in compositor-neutral form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    /// Stable compositor id, used for focus actions.
    pub id: i64,
    /// Ordering key within its output (niri `idx`, Hyprland id).
    pub idx: i64,
    pub name: String,
    /// Output (connector) name as the compositor reports it — matches `wl_output.name`.
    pub output: String,
    /// Visible on its output.
    pub active: bool,
    pub urgent: bool,
}

/// A window, for the launcher's window switcher.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Window {
    /// Compositor id (niri window id / Hyprland address), for focusing.
    pub id: String,
    pub title: String,
    /// App id / class (`com.mitchellh.ghostty`, `steam`).
    pub app_id: String,
    /// Workspace name it's on.
    pub workspace: String,
    /// Workspace id (matches `Workspace::id`).
    pub ws_id: Option<i64>,
    pub focused: bool,
    /// Floating (else tiled: in niri a tiled window spans the work area).
    pub floating: bool,
    /// Position and size in its workspace's view (output-relative,
    /// logical), when the compositor says (niri: floating windows).
    pub rect: Option<[i32; 4]>,
    /// Out of sight until it is focused; it is on no workspace meanwhile.
    pub minimized: bool,
}

/// Everything the bar and launcher need from the compositor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompState {
    /// All workspaces, sorted by (output, idx).
    pub workspaces: Vec<Workspace>,
    /// Title of the focused window ("" when none).
    pub title: String,
    /// Windows, most recently focused first (Alt-Tab order).
    pub windows: Vec<Window>,
    /// Output (connector name) with keyboard focus — where the launcher opens.
    pub focused_output: String,
    /// The focused window is fullscreen, as a game is. Only xic tells.
    pub fullscreen: bool,
    /// What windows open as, where that can be chosen as the compositor runs.
    pub opens: Option<opens::Opens>,
}

impl CompState {
    /// Whether this differs from `was` in where windows lie, and in nothing
    /// else.
    pub fn only_moved_from(&self, was: &CompState) -> bool {
        let but_place = |a: &Window, b: &Window| {
            a.id == b.id
                && a.title == b.title
                && a.app_id == b.app_id
                && a.workspace == b.workspace
                && a.ws_id == b.ws_id
                && a.focused == b.focused
                && a.floating == b.floating
        };
        self.workspaces == was.workspaces
            && self.title == was.title
            && self.focused_output == was.focused_output
            && self.fullscreen == was.fullscreen
            && self.opens == was.opens
            && self.windows.len() == was.windows.len()
            && self.windows.iter().zip(&was.windows).all(|(a, b)| but_place(a, b))
    }

    /// The name of the workspace that shows on an output.
    fn shown_on(&self, output: &str) -> &str {
        self.workspaces.iter().find(|w| w.active && w.output == output).map_or("", |w| &w.name)
    }

    /// Whether windows float on the workspace an output shows, where that can
    /// be chosen.
    pub fn floats_on(&self, output: &str) -> Option<bool> {
        Some(self.opens.as_ref()?.floats(self.shown_on(output)))
    }

    /// The setting, and its value, that has that the other way round.
    pub fn turned_on(&self, output: &str) -> Option<(&'static str, String)> {
        Some(self.opens.as_ref()?.turned(self.shown_on(output)))
    }

    /// The workspaces shown on one output's bar, in order.
    pub fn on_output<'a>(&'a self, output: &'a str) -> impl Iterator<Item = &'a Workspace> + 'a {
        self.workspaces.iter().filter(move |w| w.output == output)
    }

    /// `on_output` minus niri's spare: the unnamed empty workspace it keeps
    /// at the end, when the others are named (e.g. pinned "1".."10").
    pub fn on_output_named<'a>(&'a self, output: &'a str) -> impl Iterator<Item = &'a Workspace> + 'a {
        let named = self.on_output(output).any(|w| !w.name.is_empty());
        self.on_output(output)
            .filter(move |w| !named || !w.name.is_empty() || w.active || self.windows.iter().any(|x| x.ws_id == Some(w.id)))
    }

    pub(crate) fn sort(&mut self) {
        // Numbered workspaces list first, by number: after a monitor is
        // unplugged the compositor appends its workspaces to the remaining
        // output in whatever order they arrive (7 8 9 10 4 5 6 1 2 3). The
        // rest follow in the compositor's index order; mixing them into one
        // key would let an unnamed idx 2 jump ahead of workspace "6".
        let key = |w: &Workspace| match w.name.parse::<i64>() {
            Ok(n) => (false, n),
            Err(_) => (true, w.idx),
        };
        self.workspaces
            .sort_by(|a, b| a.output.cmp(&b.output).then(key(a).cmp(&key(b))).then(a.idx.cmp(&b.idx)).then(a.id.cmp(&b.id)));
    }
}

/// The windows a compositor shows as cards to choose among, whose icons and
/// titles it leaves to us. Only xic does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cards {
    /// Output (connector) name; empty while there are none.
    pub output: String,
    /// From left to right.
    pub titles: Vec<CardTitle>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CardTitle {
    pub title: String,
    pub app_id: String,
    /// Where it goes on the output, in the compositor's logical coordinates.
    pub at: [i32; 4],
    pub chosen: bool,
    pub style: Style,
}

/// What is written on a window's titlebar. Only xic leaves that to us.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BarTitle {
    pub window: u32,
    pub title: String,
    pub app_id: String,
    /// The output its workspace is on.
    pub output: String,
    /// How wide and high it may be, in the compositor's logical coordinates.
    pub room: (i32, i32),
}

/// What the surface that has all titlebars' drawing is cut into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BarPart {
    /// The icon and title of a window.
    Title(u32),
    /// What is on the buttons.
    Minimize,
    Maximize,
    /// On a window that is maximized.
    Restore,
    Close,
}

/// A part, and where it is on that surface.
pub type BarPiece = (BarPart, [i32; 4]);

/// How a title is written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Style {
    /// In the middle under its picture, with its app's icon.
    #[default]
    Card,
    /// What a panel asks, large and to the left.
    Question,
    /// Over some of its cards.
    Heading,
    /// On a pill of its own, over the desktop.
    Hint,
}

/// What a compositor takes from xiq's theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// Round its windows (`None`: off).
    pub border: Option<Line>,
    /// What it marks things with, in no more than two colours: the first of
    /// these is the accent.
    pub marks: Run,
    /// The same on each monitor by its name, in all accents in use, for a
    /// compositor that can keep them apart ([`Backend::rings_apart`]).
    pub each: Vec<(String, Run)>,
    /// The three accents of each monitor, the one in use first: for programs
    /// that ask the compositor.
    pub accents: Vec<(String, [Rgba; 3])>,
    pub background: Rgba,
}

impl Theme {
    /// The theme now, with these for the accents in use (the wallpaper's, where
    /// they are).
    pub fn of(accents: [Rgba; 3]) -> Self {
        use crate::config::{bg, border};
        let accents = border::two(accents);
        Theme { border: border::line_in(accents), marks: border::marks_in(accents), each: Vec::new(), accents: Vec::new(), background: bg() }
    }
}

/// What became of a key asked for ([`Backend::catch_key`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caught {
    /// Something can have it.
    Fits,
    /// It is needed for typing.
    Types,
    /// The compositor has no name for it.
    Nameless,
    /// None was pressed.
    GivenUp,
}

pub trait Backend {
    /// Short name for logs.
    fn name(&self) -> &'static str;
    /// The fd to poll for readability; -1 for none of its own.
    fn fd(&self) -> RawFd;
    /// Drain pending events. `Ok(true)` if the state changed. An error means
    /// the connection is gone (the bar keeps running without live data).
    fn on_readable(&mut self) -> io::Result<bool>;
    /// Whether the screen was unlocked since this was last asked, where the
    /// compositor drops what it is asked for while locked.
    fn unlocked(&mut self) -> bool {
        false
    }
    /// Whether the news [`Backend::on_readable`] last told of was of where
    /// windows lie, and nothing else: nothing shows that by itself.
    fn only_moved(&self) -> bool {
        false
    }
    /// Whether notifications are to stay quiet: a game is played.
    fn quiet(&self) -> bool {
        false
    }
    /// Since when it records something.
    fn recording(&self) -> Option<Instant> {
        None
    }
    /// Has the user pick something to record, or ends what is recorded.
    fn record(&self) {}
    fn state(&self) -> &CompState;
    fn cards(&self) -> &Cards {
        static NONE: Cards = Cards { output: String::new(), titles: Vec::new() };
        &NONE
    }
    /// Says that this layer surface is where the cards' titles are drawn.
    fn titles_on(&self, _: &WlSurface) {}
    /// The windows with titlebars.
    fn bar_titles(&self) -> &[BarTitle] {
        &[]
    }
    /// Says that this layer surface has what is on the titlebars, and with its
    /// next commit these pieces of it.
    fn bar_pieces_on(&self, _: &WlSurface, _: &[BarPiece]) {}
    /// Whether the compositor can draw windows small on a surface of ours.
    fn pictures(&self) -> bool {
        false
    }
    /// Has it draw these windows there, by [`Window::id`], and no others: each
    /// in a place of x, y, width and height on the surface, in the
    /// compositor's units, from the surface's next commit on.
    fn show_pictures(&self, _: &WlSurface, _: &[(String, [i32; 4])]) {}
    /// Ask the compositor to focus a workspace (by [`Workspace::id`]).
    fn focus_workspace(&self, id: i64);
    /// Ask the compositor to focus a window (by [`Window::id`]).
    fn focus_window(&self, id: &str);
    /// The same for one the user picked: the pointer is to go there too, where
    /// the compositor can be asked for that.
    fn go_to_window(&self, id: &str) {
        self.focus_window(id);
    }
    /// Do something to a window (dock menu).
    fn window_action(&self, id: &str, a: WinAction);
    /// Whether windows can float, and so be told to.
    fn floats(&self) -> bool {
        true
    }
    /// The compositor's own settings that can be changed as it runs; none
    /// where its configuration is a file.
    fn settings(&self) -> &[Setting] {
        &[]
    }
    fn set_setting(&self, _name: &str, _value: &str) {}
    /// Asks for the next key pressed, to be told instead of done
    /// ([`Caught`]), or not any more.
    fn catch_key(&self, _on: bool) {}
    /// The sizes and rates that the output of this name can have, where the
    /// compositor says; none for one that can have no other.
    fn modes(&self, _output: &str) -> &[ScreenMode] {
        &[]
    }
    /// Whether `name` was changed for good.
    fn keeps(&self, _name: &str) -> bool {
        false
    }
    /// Sets `name` and saves it, to be set again on every later connection.
    fn keep_setting(&mut self, name: &str, value: &str) {
        self.set_setting(name, value);
    }
    /// Forgets what was saved for `name` and puts it back to its default.
    fn forget_setting(&mut self, _name: &str) {}
    /// Whether every monitor's windows can have a border in its own colours.
    fn rings_apart(&self) -> bool {
        false
    }
    /// Gives the theme to a compositor that is asked over a protocol; the
    /// others read a file (`export_theme`). Its colours are to turn over that
    /// long, as xiq's do.
    fn theme(&self, _: Theme, _over: std::time::Duration) {}
    /// The theme's colours were picked by hand: the next `theme` sends them
    /// though they were sent before.
    fn theme_again(&self) {}
    /// Lock or end the session, where the compositor itself is asked; false
    /// where a command does that.
    fn session(&self, _: SessionAct) -> bool {
        false
    }
}

/// A size and rate that an output can have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScreenMode {
    /// In its own pixels.
    pub size: (u32, u32),
    /// Refreshes a second, in thousandths.
    pub rate: i32,
    /// It has it now.
    pub current: bool,
    /// It has it while none is chosen.
    pub usual: bool,
}

/// A setting of the compositor's, as it tells it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setting {
    pub name: String,
    pub value: String,
    /// What a value may be, in words.
    pub takes: String,
    /// How to offer it: "number LEAST MOST STEP", "choice A B", ...
    pub shape: String,
    /// What it is when nobody has changed it, where the compositor says.
    pub default: Option<String>,
    /// Changed on xiq's page, and so saved: set on what the page is shown.
    pub kept: bool,
}

/// What is asked of the session as a whole.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionAct {
    Lock,
    Quit,
}

/// Things the dock's menu can do to a window.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WinAction {
    Close,
    Fullscreen,
    ToggleFloating,
    /// To the monitor with this output name.
    MoveToMonitor(String),
}

/// Pick the backend for the running compositor.
pub fn detect() -> Option<Box<dyn Backend>> {
    if let Ok(path) = std::env::var("NIRI_SOCKET") {
        if !path.is_empty() {
            match niri::Niri::connect(&path) {
                Ok(b) => return Some(Box::new(b)),
                Err(e) => eprintln!("xiq: niri IPC unavailable: {e}"),
            }
        }
    }
    if let Ok(sig) = std::env::var("HYPRLAND_INSTANCE_SIGNATURE") {
        if !sig.is_empty() {
            match hyprland::Hyprland::connect(&sig) {
                Ok(b) => return Some(Box::new(b)),
                Err(e) => eprintln!("xiq: Hyprland IPC unavailable: {e}"),
            }
        }
    }
    None
}

/// Line reader over a non-blocking stream: accumulates bytes and yields
/// complete `\n`-terminated lines. Shared by both backends.
#[derive(Default)]
pub struct Lines {
    buf: Vec<u8>,
}

impl Lines {
    /// Read everything currently available from `r` and return the complete
    /// lines. `Err(UnexpectedEof)` when the peer closed the connection.
    pub fn drain(&mut self, r: &mut impl io::Read) -> io::Result<Vec<String>> {
        let mut chunk = [0u8; 16 * 1024];
        let mut eof = false;
        loop {
            match r.read(&mut chunk) {
                Ok(0) => {
                    eof = true;
                    break;
                }
                Ok(n) => self.buf.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        let mut out = Vec::new();
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            out.push(String::from_utf8_lossy(&line[..line.len() - 1]).into_owned());
        }
        // Hand over the last complete lines first; the next call (which reads
        // 0 bytes again) reports the closed connection.
        if eof && out.is_empty() {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_split_across_reads() {
        let mut l = Lines::default();
        let mut a: &[u8] = b"one\ntw";
        assert_eq!(l.drain(&mut a).unwrap(), ["one"]);
        assert_eq!(l.buf, b"tw", "partial line is kept for the next read");
        let mut b: &[u8] = b"o\n";
        assert_eq!(l.drain(&mut b).unwrap(), ["two"]);
        let mut c: &[u8] = b"";
        assert!(l.drain(&mut c).is_err(), "closed with nothing left -> error");
    }

    #[test]
    fn on_output_filters() {
        let ws = |id, out: &str| Workspace {
            id,
            idx: id,
            name: id.to_string(),
            output: out.into(),
            active: false,
            urgent: false,
        };
        let s = CompState { workspaces: vec![ws(1, "A"), ws(2, "B"), ws(3, "A")], title: String::new(), ..Default::default() };
        let ids: Vec<_> = s.on_output("A").map(|w| w.id).collect();
        assert_eq!(ids, [1, 3]);
    }

    #[test]
    fn sort_numbers_first_then_index() {
        let ws = |id, idx, name: &str| Workspace {
            id,
            idx,
            name: name.into(),
            output: "A".into(),
            active: false,
            urgent: false,
        };
        // An unplugged monitor's workspaces arrive appended out of order, and
        // an unnamed workspace has a lower idx than a numbered one.
        let mut s = CompState {
            workspaces: vec![ws(7, 1, "7"), ws(20, 2, ""), ws(4, 3, "4"), ws(30, 4, "web"), ws(1, 5, "1")],
            ..Default::default()
        };
        s.sort();
        let names: Vec<_> = s.workspaces.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["1", "4", "7", "", "web"]);
    }
}
