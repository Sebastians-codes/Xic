//! xic backend: `xic_shell_v1`, xic's own protocol with its shell
//! (`xic/protocols/xic-shell-v1.xml`).
//!
//! xic offers it only on the connection of a program it started itself, so
//! it is bound on xiq's one Wayland connection: seeing the global in the
//! registry is how xiq knows it runs on xic. There is no fd of its own to
//! watch. xic sends what changed, each batch ending in `done`.

use std::collections::BTreeMap;
use std::io;
use std::os::fd::RawFd;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

use super::{Backend, CardTitle, Cards, CompState, SessionAct, Setting, WinAction, Window, Workspace};
use crate::app::AppState;
use crate::config::Rgba;
use protocol::xic_shell_v1::{self, Event, WindowState, WorkspaceState, XicShellV1};

mod theme;

/// The client bindings, generated from xic's own copy of the protocol.
pub mod protocol {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("../xic/protocols/xic-shell-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("../xic/protocols/xic-shell-v1.xml");

    /// So that a change of the protocol rebuilds the above.
    const _: &str = include_str!("../../../../xic/protocols/xic-shell-v1.xml");
}

pub const GLOBAL: &str = "xic_shell_v1";
/// The newest version we speak, and the one that can be asked to lock. From
/// 3 on xic tells its settings, from 5 on where Alt+Tab's titles go.
const VERSION: u32 = 5;
const CARDS_SINCE: u32 = 5;
const LOCK_SINCE: u32 = 2;

struct Shown {
    name: String,
    output: String,
    active: bool,
}

struct Open {
    workspace: u32,
    focused: bool,
    fullscreen: bool,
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
    /// In the order xic first told them.
    settings: Vec<Setting>,
    /// Alt+Tab's cards: their output, the window chosen, and each window with
    /// its title's place.
    cards_on: String,
    chosen: u32,
    cards: Vec<(u32, [i32; 4])>,
}

fn has<T: Copy>(state: WEnum<T>, bit: T) -> bool
where
    T: Into<u32>,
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
                self.windows.insert(window, Open { workspace, focused, fullscreen, app_id, title });
            }
            Event::WindowClosed { window } => {
                self.windows.remove(&window);
                self.recent.retain(|&w| w != window);
            }
            Event::FocusedOutput { output } => self.focused_output = output,
            Event::Done => {
                if let Some((&number, _)) = self.windows.iter().find(|(_, w)| w.focused) {
                    self.recent.retain(|&w| w != number);
                    self.recent.insert(0, number);
                }
                return true;
            }
            Event::Setting { name, value, takes, shape } => {
                let new = Setting { name, value, takes, shape };
                match self.settings.iter_mut().find(|s| s.name == new.name) {
                    Some(s) => *s = new,
                    None => self.settings.push(new),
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
                floating: false,
                rect: None,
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

#[derive(Default)]
struct Heard {
    model: Model,
    /// The state of the last whole batch, until the backend takes it.
    news: Option<(CompState, Vec<Setting>, Cards)>,
    locked: bool,
    /// The screen was unlocked: news for the backend, though no state changed.
    unlocked: bool,
    /// The accent and background xic was last given colours of.
    themed: Option<(Rgba, Rgba)>,
}

/// What the shell object hears, shared with whoever asks: the backend, and
/// the thread that waits for the screen to be locked before a suspend.
#[derive(Clone, Default)]
pub struct Link(Arc<(Mutex<Heard>, Condvar)>);

impl Link {
    fn heard(&self) -> MutexGuard<'_, Heard> {
        self.0 .0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// True when there is a new state to take.
    fn hear(&self, event: Event) -> bool {
        let mut heard = self.heard();
        if let Event::Locked { locked } = event {
            heard.locked = locked != 0;
            // What was sent since the screen was covered was dropped: xic
            // says `locked` only later. The theme is given again.
            heard.themed = None;
            heard.unlocked = !heard.locked;
            self.0 .1.notify_all();
            return heard.unlocked;
        }
        let done = heard.model.apply(event);
        if done {
            heard.news = Some((heard.model.state(), heard.model.settings.clone(), heard.model.cards()));
        }
        done
    }

    /// Waits at most `patience` for the screen to be locked; whether it is.
    fn wait_locked(&self, patience: Duration) -> bool {
        let waited = self.0 .1.wait_timeout_while(self.heard(), patience, |h| !h.locked);
        waited.unwrap_or_else(PoisonError::into_inner).0.locked
    }
}

/// The shell object bound, for what asks from outside the backend.
static SESSION: Mutex<Option<(XicShellV1, Link)>> = Mutex::new(None);

/// Asks xic to lock; false for one too old to be asked.
fn ask_lock(shell: &XicShellV1) -> bool {
    if shell.version() < LOCK_SINCE {
        eprintln!("xiq: this xic is too old to be asked to lock; rebuild it");
        return false;
    }
    shell.lock();
    true
}

/// On xic: has the screen locked, and with `wait` returns once xic says it is
/// (or after that long). False elsewhere, and on an xic that can't be asked:
/// xiq then starts its own locker.
pub fn lock(wait: Option<Duration>) -> bool {
    let session = SESSION.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let Some((shell, link)) = session else { return false };
    if !ask_lock(&shell) {
        return false;
    }
    // We may be off the thread that flushes.
    if let Some(backend) = shell.backend().upgrade() {
        let _ = backend.flush();
    }
    if let Some(patience) = wait {
        if !link.wait_locked(patience) {
            eprintln!("xiq: xic didn't say the screen is locked in time");
        }
    }
    true
}

pub struct Xic {
    shell: XicShellV1,
    link: Link,
    state: CompState,
    settings: Vec<Setting>,
    cards: Cards,
    unlocked: bool,
}

impl Xic {
    /// Binds the shell global announced as `name`, at `version`.
    pub fn bind(registry: &WlRegistry, name: u32, version: u32, qh: &QueueHandle<AppState>) -> Self {
        let link = Link::default();
        let shell: XicShellV1 = registry.bind(name, version.min(VERSION), qh, link.clone());
        *SESSION.lock().unwrap_or_else(PoisonError::into_inner) = Some((shell.clone(), link.clone()));
        Xic { shell, link, state: CompState::default(), settings: Vec::new(), cards: Cards::default(), unlocked: false }
    }
}

impl Backend for Xic {
    fn name(&self) -> &'static str {
        "xic"
    }

    /// None of its own (`poll` passes over -1): the events come on the
    /// Wayland connection.
    fn fd(&self) -> RawFd {
        -1
    }

    fn on_readable(&mut self) -> io::Result<bool> {
        let (news, unlocked) = {
            let mut heard = self.link.heard();
            (heard.news.take(), std::mem::take(&mut heard.unlocked))
        };
        self.unlocked |= unlocked;
        let Some((state, settings, cards)) = news else { return Ok(unlocked) };
        let changed = state != self.state || settings != self.settings || cards != self.cards;
        (self.state, self.settings, self.cards) = (state, settings, cards);
        Ok(changed || unlocked)
    }

    fn unlocked(&mut self) -> bool {
        std::mem::take(&mut self.unlocked)
    }

    fn state(&self) -> &CompState {
        &self.state
    }

    fn cards(&self) -> &Cards {
        &self.cards
    }

    fn titles_on(&self, surface: &WlSurface) {
        if self.shell.version() >= CARDS_SINCE {
            self.shell.titles_surface(surface);
        }
    }

    fn focus_workspace(&self, id: i64) {
        if let Ok(number) = u32::try_from(id) {
            self.shell.focus_workspace(number);
        }
    }

    fn focus_window(&self, id: &str) {
        if let Ok(number) = id.parse() {
            self.shell.focus_window(number);
        }
    }

    fn window_action(&self, id: &str, a: WinAction) {
        let Ok(number) = id.parse() else { return };
        match a {
            WinAction::Close => self.shell.close_window(number),
            WinAction::Fullscreen => self.shell.toggle_window_fullscreen(number),
            // xic has no floating windows yet, and one monitor.
            WinAction::ToggleFloating | WinAction::MoveToMonitor(_) => {}
        }
    }

    fn floats(&self) -> bool {
        false
    }

    fn settings(&self) -> &[Setting] {
        &self.settings
    }

    fn set_setting(&self, name: &str, value: &str) {
        // Told of only by an xic that can be asked.
        if !self.settings.is_empty() {
            self.shell.set(name.to_string(), value.to_string());
        }
    }

    fn theme(&self, accent: Rgba, background: Rgba) {
        let mut heard = self.link.heard();
        // One that tells no ring cannot be set one, and a locked one drops
        // what is set: both are asked again later.
        let ring = heard.model.settings.iter().any(|s| s.name == "focus-ring");
        if !ring || heard.locked || heard.themed == Some((accent, background)) {
            return;
        }
        heard.themed = Some((accent, background));
        let colours = theme::colours(accent, background);
        for (name, colour) in ["focus-ring", "focus-ring-end", "shadow-colour"].into_iter().zip(colours) {
            self.shell.set(name.to_string(), format!("{colour:06x}"));
        }
    }

    fn session(&self, act: SessionAct) -> bool {
        match act {
            SessionAct::Lock => ask_lock(&self.shell),
            SessionAct::Quit => {
                self.shell.quit();
                true
            }
        }
    }
}

impl Dispatch<XicShellV1, Link> for AppState {
    fn event(
        state: &mut Self,
        _: &XicShellV1,
        event: xic_shell_v1::Event,
        link: &Link,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if link.hear(event) {
            state.on_backend_readable();
        }
    }
}

#[cfg(test)]
mod tests;
