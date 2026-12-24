//! What xic has said over `xic_shell_v1`, and what xiq makes of it. It owns
//! no connection and asks xic for nothing: that is the parent's.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use wayland_client::WEnum;

use super::protocol::xic_shell_v1::{Event, WindowState, WorkspaceState};
use crate::services::compositor::{CardTitle, Cards, CompState, Setting, Window, Workspace};

struct Shown {
    name: String,
    output: String,
    active: bool,
}

struct Open {
    workspace: u32,
    focused: bool,
    fullscreen: bool,
    floating: bool,
    /// Where it lies on its monitor, once told; only of one that floats.
    place: Option<[i32; 4]>,
    app_id: String,
    title: String,
}

/// What xic has said, by its numbers. Pure.
#[derive(Default)]
pub struct Model {
    workspaces: BTreeMap<u32, Shown>,
    windows: BTreeMap<u32, Open>,
    /// Windows that had the focus, the last first: xic tells no history.
    recent: Vec<u32>,
    focused_output: String,
    /// A game is played.
    pub(super) quiet: bool,
    /// Since when something is recorded.
    pub(super) recording: Option<Instant>,
    /// In the order xic first told them.
    pub(super) settings: Vec<Setting>,
    /// Alt+Tab's cards: their output, the window chosen, and each window with
    /// its title's place.
    cards_on: String,
    chosen: u32,
    cards: Vec<(u32, [i32; 4])>,
}

fn has<T>(state: WEnum<T>, bit: T) -> bool
where
    T: Copy + Into<u32>,
    u32: From<WEnum<T>>,
{
    u32::from(state) & bit.into() != 0
}

impl Model {
    /// Takes one event in; true when it ends a batch, so that the state is
    /// consistent.
    pub fn apply(&mut self, event: Event) -> bool {
        match event {
            Event::Workspace { workspace, name, output, state } => {
                let active = has(state, WorkspaceState::Active);
                self.workspaces.insert(workspace, Shown { name, output, active });
            }
            Event::Window { window, workspace, state, app_id, title } => {
                let focused = has(state, WindowState::Focused);
                let fullscreen = has(state, WindowState::Fullscreen);
                let floating = has(state, WindowState::Floating);
                let was = self.windows.get(&window).filter(|_| floating);
                let place = was.and_then(|w| w.place);
                let open = Open { workspace, focused, fullscreen, floating, place, app_id, title };
                self.windows.insert(window, open);
            }
            Event::Place { window, x, y, width, height } => {
                if let Some(w) = self.windows.get_mut(&window) {
                    w.place = Some([x, y, width, height]);
                }
            }
            Event::WindowClosed { window } => {
                self.windows.remove(&window);
                self.recent.retain(|&w| w != window);
            }
            Event::FocusedOutput { output } => self.focused_output = output,
            Event::Quiet { quiet } => self.quiet = quiet != 0,
            Event::Recording { on, past } => {
                let past = Duration::from_millis(past.into());
                self.recording = Instant::now().checked_sub(past).filter(|_| on != 0);
            }
            Event::Done => {
                if let Some((&number, _)) = self.windows.iter().find(|(_, w)| w.focused) {
                    self.recent.retain(|&w| w != number);
                    self.recent.insert(0, number);
                }
                return true;
            }
            Event::Setting { name, value, takes, shape } => {
                let new = Setting { name, value, takes, shape, default: None, kept: false };
                match self.settings.iter_mut().find(|s| s.name == new.name) {
                    Some(s) => *s = Setting { default: s.default.take(), ..new },
                    None => self.settings.push(new),
                }
            }
            Event::SettingDefault { name, value } => {
                if let Some(s) = self.settings.iter_mut().find(|s| s.name == name) {
                    s.default = Some(value);
                }
            }
            Event::Cards { output, chosen } => {
                (self.cards_on, self.chosen) = (output, chosen);
                self.cards.clear();
            }
            Event::Card { window, x, y, width, height } => self.cards.push((window, [x, y, width, height])),
            Event::Refused { why, .. } => eprintln!("xiq: xic: {why}"),
            Event::Locked { .. } | Event::Dumped { .. } => {}
        }
        false
    }

    /// The cards, with what their windows are called now.
    pub fn cards(&self) -> Cards {
        let title = |&(window, at): &(u32, [i32; 4])| {
            let w = self.windows.get(&window)?;
            Some(CardTitle { title: w.title.clone(), app_id: w.app_id.clone(), at, chosen: window == self.chosen })
        };
        Cards { output: self.cards_on.clone(), titles: self.cards.iter().filter_map(title).collect() }
    }

    pub fn state(&self) -> CompState {
        let workspace = |(&number, w): (&u32, &Shown)| Workspace {
            id: number.into(),
            idx: number.into(),
            name: w.name.clone(),
            output: w.output.clone(),
            active: w.active,
            urgent: false,
        };
        let window = |number: u32| {
            let w = self.windows.get(&number)?;
            Some(Window {
                id: number.to_string(),
                title: w.title.clone(),
                app_id: w.app_id.clone(),
                workspace: self.workspaces.get(&w.workspace).map_or_else(String::new, |s| s.name.clone()),
                ws_id: Some(w.workspace.into()),
                focused: w.focused,
                floating: w.floating,
                rect: w.place,
            })
        };
        // Most recently focused first; those never focused after, oldest first.
        let unfocused = self.windows.keys().filter(|n| !self.recent.contains(n));
        let order = self.recent.iter().chain(unfocused);
        let mut state = CompState {
            workspaces: self.workspaces.iter().map(workspace).collect(),
            title: self.windows.values().find(|w| w.focused).map_or_else(String::new, |w| w.title.clone()),
            windows: order.filter_map(|&n| window(n)).collect(),
            focused_output: self.focused_output.clone(),
            fullscreen: self.windows.values().any(|w| w.focused && w.fullscreen),
        };
        state.sort();
        state
    }
}
