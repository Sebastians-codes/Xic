//! What xic has said over `xic_shell_v1`, and what xiq makes of it. It owns
//! no connection and asks xic for nothing: that is the parent's.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use wayland_client::WEnum;

use super::protocol::xic_shell_v1::{Event, LabelKind, ModeState, WindowState, WorkspaceState};
use crate::services::compositor::opens::Opens;
use crate::services::compositor::{BarTitle, CardTitle, Cards, CompState, ScreenMode, Setting, Style, Window, Workspace};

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
    minimized: bool,
    /// Where it lies on its monitor, once told; only of one that floats.
    place: Option<[i32; 4]>,
    /// The room for the title on its titlebar, if it has one.
    bar: Option<(i32, i32)>,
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
    /// What each output offers, the one told of last at the end.
    pub(super) modes: Vec<(String, Vec<ScreenMode>)>,
    /// Alt+Tab's cards: their output, the window chosen, and each window with
    /// its title's place.
    cards_on: String,
    chosen: u32,
    cards: Vec<(u32, [i32; 4])>,
    /// Where the user is asked what to record or to share, and what to write
    /// there: its kind, a window, an output or an app, and its place.
    choice_on: String,
    labels: Vec<(LabelKind, u32, String, [i32; 4])>,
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
                let minimized = has(state, WindowState::Minimized);
                let was = self.windows.get(&window);
                let place = was.filter(|_| floating).and_then(|w| w.place);
                let bar = was.and_then(|w| w.bar);
                let open = Open { workspace, focused, fullscreen, floating, minimized, place, bar, app_id, title };
                self.windows.insert(window, open);
            }
            Event::Place { window, x, y, width, height } => {
                if let Some(w) = self.windows.get_mut(&window) {
                    w.place = Some([x, y, width, height]);
                }
            }
            Event::Titlebar { window, width, height } => {
                if let Some(w) = self.windows.get_mut(&window) {
                    w.bar = Some((width, height)).filter(|r| r.0 > 0 && r.1 > 0);
                }
            }
            Event::WindowClosed { window } => {
                self.windows.remove(&window);
                self.recent.retain(|&w| w != window);
            }
            Event::FocusedOutput { output } => self.focused_output = output,
            Event::Quiet { quiet } => self.quiet = quiet != 0,
            // (A key is only told to whoever asks for one, which nothing here does yet.)
            Event::Key { .. } | Event::Caught { .. } => {}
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
            Event::Modes { output } => {
                self.modes.retain(|(name, _)| *name != output);
                self.modes.push((output, Vec::new()));
            }
            Event::Mode { width, height, refresh, state } => {
                let size = (width.max(0) as u32, height.max(0) as u32);
                let (current, usual) = (has(state, ModeState::Current), has(state, ModeState::Usual));
                if let Some((_, modes)) = self.modes.last_mut() {
                    modes.push(ScreenMode { size, rate: refresh, current, usual });
                }
            }
            Event::Cards { output, chosen } => {
                (self.cards_on, self.chosen) = (output, chosen);
                self.cards.clear();
            }
            Event::Card { window, x, y, width, height } => self.cards.push((window, [x, y, width, height])),
            Event::Choice { output } => {
                self.choice_on = output;
                self.labels.clear();
            }
            Event::Label { kind: WEnum::Value(kind), window, name, x, y, width, height } => {
                self.labels.push((kind, window, name, [x, y, width, height]));
            }
            Event::Label { .. } => {}
            Event::Refused { why, .. } => eprintln!("xiq: xic: {why}"),
            Event::Locked { .. } | Event::Dumped { .. } => {}
        }
        false
    }

    /// What is on the titlebars, the oldest window's first.
    pub fn bar_titles(&self) -> Vec<BarTitle> {
        let title = |(&window, w): (&u32, &Open)| {
            let output = self.workspaces.get(&w.workspace)?.output.clone();
            Some(BarTitle { window, title: w.title.clone(), app_id: w.app_id.clone(), output, room: w.bar? })
        };
        self.windows.iter().filter_map(title).collect()
    }

    /// The cards, with what their windows are called now.
    pub fn cards(&self) -> Cards {
        if !self.choice_on.is_empty() {
            return Cards { output: self.choice_on.clone(), titles: self.labels.iter().map(|l| self.label(l)).collect() };
        }
        let title = |&(window, at): &(u32, [i32; 4])| {
            let w = self.windows.get(&window)?;
            Some(CardTitle { title: w.title.clone(), app_id: w.app_id.clone(), at, chosen: window == self.chosen, style: Style::Card })
        };
        Cards { output: self.cards_on.clone(), titles: self.cards.iter().filter_map(title).collect() }
    }

    /// What is written at one place of the panel that asks what to record or
    /// to share; the question then has the id of the app that asks.
    fn label(&self, (kind, window, name, at): &(LabelKind, u32, String, [i32; 4])) -> CardTitle {
        let several = self.labels.iter().filter(|l| l.0 == LabelKind::Screen).count() > 1;
        let (style, text) = match kind {
            LabelKind::Question => (Style::Question, "What do you want to record?".into()),
            LabelKind::Share => (Style::Question, "What do you want to share?".into()),
            LabelKind::Screens if self.labels.iter().any(|l| l.0 == LabelKind::Sound) => (Style::Heading, "Screen or sound".into()),
            LabelKind::Screens => (Style::Heading, "Screen".into()),
            LabelKind::Windows => (Style::Heading, "Windows".into()),
            LabelKind::Screen if several => (Style::Card, format!("Whole screen, {name}")),
            LabelKind::Screen => (Style::Card, "Whole screen".into()),
            LabelKind::Area => (Style::Card, "Select an area".into()),
            LabelKind::Sound => (Style::Card, "Only sound".into()),
            LabelKind::Hint => (Style::Hint, "Drag over what to record, or click a window. Esc cancels".into()),
            _ => (Style::Card, String::new()),
        };
        let open = self.windows.get(window).filter(|_| *kind == LabelKind::Window);
        let title = open.map_or(text, |w| w.title.clone());
        let app_id = match kind {
            LabelKind::Share => name.clone(),
            _ => open.map(|w| w.app_id.clone()).unwrap_or_default(),
        };
        CardTitle { title, app_id, at: *at, chosen: true, style }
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
                ws_id: (!w.minimized).then_some(w.workspace.into()),
                focused: w.focused,
                floating: w.floating,
                rect: w.place,
                minimized: w.minimized,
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
            opens: Opens::told(&self.settings),
        };
        state.sort();
        state
    }
}
