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
use std::time::{Duration, Instant};

use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum};

use super::{Backend, Caught, BarPart, BarPiece, BarTitle, Cards, CompState, ScreenMode, SessionAct, Setting, Theme, WinAction};
use crate::app::AppState;
use protocol::xic_shell_v1::{self, CaughtOutcome, Event, TitlebarPart, XicShellV1};
use saved::Saved;

mod model;
pub mod saved;

pub mod theme;
pub use model::Model;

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
/// 3 on xic tells its settings, from 5 on also what each is by default, from
/// 6 on where Alt+Tab's titles go, from 8 on where floating windows lie, from
/// 14 on what sizes and rates each output offers, and from 15 on which windows
/// are minimized or have titlebars; it then draws windows small where it is told
/// to. From 16 on it takes the pointer along to a window, and from 17 on the
/// user's keys can be other ones.
const VERSION: u32 = 17;
/// It can be asked to go to a window with the pointer.
const GO_TO_SINCE: u32 = 16;
/// xic can be asked to record.
const RECORD_SINCE: u32 = 10;
/// It can be asked for the next key.
const CATCH_SINCE: u32 = 17;
const CARDS_SINCE: u32 = 6;
const TITLEBARS_SINCE: u32 = 15;
/// It draws windows small on a surface of ours.
const PICTURES_SINCE: u32 = 15;
const LOCK_SINCE: u32 = 2;
const SETTINGS_SINCE: u32 = 3;

/// What each output offers, by its name.
type Modes = Vec<(String, Vec<ScreenMode>)>;

/// A whole batch: the state and what else is told.
struct News {
    state: CompState,
    settings: Vec<Setting>,
    cards: Cards,
    /// A game is played.
    quiet: bool,
    recording: Option<Instant>,
    modes: Modes,
    bars: Vec<BarTitle>,
}

#[derive(Default)]
struct Heard {
    model: Model,
    /// The state of the last whole batch, until the backend takes it.
    news: Option<News>,
    locked: bool,
    /// The screen was unlocked: news for the backend, though no state changed.
    unlocked: bool,
    /// The theme xic was last given.
    themed: Option<Theme>,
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
            let model = &heard.model;
            heard.news = Some(News {
                state: model.state(),
                settings: model.settings.clone(),
                cards: model.cards(),
                quiet: model.quiet,
                recording: model.recording,
                modes: model.modes.clone(),
                bars: model.bar_titles(),
            });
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
    quiet: bool,
    recording: Option<Instant>,
    modes: Modes,
    bars: Vec<BarTitle>,
    saved: Saved,
    /// What was asked to be set that xic has not yet been seen to hold:
    /// sent again after an unlock. It drops what it is sent from when it
    /// covers the screen, which it says only later.
    untaken: BTreeMap<String, String>,
    unlocked: bool,
    /// The last news was of where windows lie, and nothing else.
    only_moved: bool,
}

impl Xic {
    /// Binds the shell global announced as `name`, at `version`, and sends
    /// what `saved` holds at once: it goes out with the binding, so xic has
    /// it before anything else is said.
    pub fn bind(registry: &WlRegistry, name: u32, version: u32, qh: &QueueHandle<AppState>, saved: Saved) -> Self {
        let link = Link::default();
        let shell: XicShellV1 = registry.bind(name, version.min(VERSION), qh, link.clone());
        *SESSION.lock().unwrap_or_else(PoisonError::into_inner) = Some((shell.clone(), link.clone()));
        let untaken = saved.all().map(|(name, value)| (name.to_string(), value.to_string())).collect();
        send_untaken(&shell, &untaken);
        Xic { shell, link, state: CompState::default(), settings: Vec::new(), cards: Cards::default(), quiet: false, recording: None, modes: Vec::new(), bars: Vec::new(), saved, untaken, unlocked: false, only_moved: false }
    }
}

impl Xic {
    /// Keeps `value` to be sent again until xic is seen to hold it. One it
    /// is told to hold already, with nothing else on the way, needs no more.
    fn await_taken(&mut self, name: &str, value: &str) {
        let held = self.settings.iter().any(|s| s.name == name && s.value == value);
        if saved::ours(name) && (!held || self.untaken.contains_key(name)) {
            self.untaken.insert(name.to_string(), value.to_string());
        }
    }
}

/// Sets what xic has not taken. A name or value it has no use for it
/// refuses, alone; while the screen is covered it drops them all.
fn send_untaken(shell: &XicShellV1, untaken: &BTreeMap<String, String>) {
    if shell.version() >= SETTINGS_SINCE {
        for (name, value) in untaken {
            shell.set(name.clone(), value.clone());
        }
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
        if let Some(News { settings, .. }) = &news {
            // Once seen it has been taken, and is not sent again: what
            // `xic set` tries out after that holds.
            for s in settings {
                if self.untaken.get(&s.name) == Some(&s.value) {
                    self.untaken.remove(&s.name);
                }
            }
        }
        if unlocked {
            send_untaken(&self.shell, &self.untaken);
        }
        let Some(News { state, settings, cards, quiet, recording, modes, bars }) = news else {
            // An unlock alone is not the news before it.
            self.only_moved = false;
            return Ok(unlocked);
        };
        let same = settings == self.settings && cards == self.cards && quiet == self.quiet && recording == self.recording && modes == self.modes && bars == self.bars;
        let changed = state != self.state || !same;
        self.only_moved = changed && same && !unlocked && state.only_moved_from(&self.state);
        (self.state, self.settings, self.cards, self.quiet, self.recording, self.modes) = (state, settings, cards, quiet, recording, modes);
        self.bars = bars;
        Ok(changed || unlocked)
    }

    fn only_moved(&self) -> bool {
        self.only_moved
    }

    fn quiet(&self) -> bool {
        self.quiet
    }

    fn recording(&self) -> Option<Instant> {
        self.recording
    }

    fn record(&self) {
        if self.shell.version() >= RECORD_SINCE {
            self.shell.record();
        }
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

    fn bar_titles(&self) -> &[BarTitle] {
        &self.bars
    }

    fn bar_pieces_on(&self, surface: &WlSurface, pieces: &[BarPiece]) {
        if self.shell.version() < TITLEBARS_SINCE {
            return;
        }
        self.shell.titlebar_surface(surface);
        for &(part, [x, y, w, h]) in pieces {
            let (part, window) = match part {
                BarPart::Title(window) => (TitlebarPart::Title, window),
                BarPart::Minimize => (TitlebarPart::Minimize, 0),
                BarPart::Maximize => (TitlebarPart::Maximize, 0),
                BarPart::Restore => (TitlebarPart::Restore, 0),
                BarPart::Close => (TitlebarPart::Close, 0),
            };
            self.shell.titlebar_piece(surface, part, window, x, y, w, h);
        }
    }

    fn pictures(&self) -> bool {
        self.shell.version() >= PICTURES_SINCE
    }

    fn show_pictures(&self, surface: &WlSurface, windows: &[(String, [i32; 4])]) {
        if !self.pictures() {
            return;
        }
        self.shell.pictures(surface);
        for (id, [x, y, w, h]) in windows {
            if let Ok(number) = id.parse() {
                self.shell.picture(surface, number, *x, *y, *w, *h);
            }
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

    fn go_to_window(&self, id: &str) {
        match id.parse() {
            Ok(number) if self.shell.version() >= GO_TO_SINCE => self.shell.go_to_window(number),
            _ => self.focus_window(id),
        }
    }

    fn window_action(&self, id: &str, a: WinAction) {
        let Ok(number) = id.parse() else { return };
        match a {
            WinAction::Close => self.shell.close_window(number),
            WinAction::Fullscreen => self.shell.toggle_window_fullscreen(number),
            // xic_shell_v1 has no request to float a window or move it.
            WinAction::ToggleFloating | WinAction::MoveToMonitor(_) => {}
        }
    }

    fn floats(&self) -> bool {
        false
    }

    fn settings(&self) -> &[Setting] {
        &self.settings
    }

    fn modes(&self, output: &str) -> &[ScreenMode] {
        let found = self.modes.iter().find(|(name, _)| name == output);
        found.map_or(&[], |(_, modes)| modes)
    }

    fn set_setting(&self, name: &str, value: &str) {
        // Told of only by an xic that can be asked.
        if !self.settings.is_empty() {
            self.shell.set(name.to_string(), value.to_string());
        }
    }

    fn catch_key(&self, on: bool) {
        if self.shell.version() >= CATCH_SINCE {
            self.shell.catch_key(on as u32);
        }
    }

    fn keeps(&self, name: &str) -> bool {
        self.saved.has(name)
    }

    fn keep_setting(&mut self, name: &str, value: &str) {
        self.set_setting(name, value);
        self.await_taken(name, value);
        // Back at its default it is not a change any more, so that a later
        // default reaches it.
        let default = self.settings.iter().find(|s| s.name == name).and_then(|s| s.default.as_deref());
        match default == Some(value) {
            true => self.saved.remove(name),
            false => self.saved.insert(name, value),
        }
    }

    fn forget_setting(&mut self, name: &str) {
        let default = self.settings.iter().find(|s| s.name == name).and_then(|s| s.default.clone());
        let themed = name == theme::SHADOW;
        match default {
            Some(value) => {
                self.set_setting(name, &value);
                // The theme, not the default, is to stand for its colour.
                match themed {
                    true => drop(self.untaken.remove(name)),
                    false => self.await_taken(name, &value),
                }
            }
            None => drop(self.untaken.remove(name)),
        }
        self.saved.remove(name);
        // The theme's takes over again once xic has told of this.
        if themed {
            self.link.heard().themed = None;
        }
    }

    fn theme(&self, theme: Theme, over: Duration) {
        let mut heard = self.link.heard();
        // One that tells no ring cannot be set one, and a locked one drops
        // what is set: both are asked again later.
        let ring = heard.model.settings.iter().any(|s| s.name == "focus-ring");
        if !ring || heard.locked || heard.themed.as_ref() == Some(&theme) {
            return;
        }
        self.shell.set(theme::FADE.to_string(), over.as_millis().to_string());
        let settings = theme::settings(&theme);
        heard.themed = Some(theme);
        for (name, value) in settings {
            // (One from before it had the accents refuses them.)
            if name == theme::ACCENTS && !heard.model.settings.iter().any(|s| s.name == name) {
                continue;
            }
            // What the user saved wins over the theme.
            let value = self.saved.get(name).map_or(value, str::to_string);
            self.shell.set(name.to_string(), value);
        }
    }

    fn rings_apart(&self) -> bool {
        self.link.heard().model.settings.iter().any(|s| s.name == theme::EACH)
    }

    fn theme_again(&self) {
        self.link.heard().themed = None;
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

fn caught(outcome: WEnum<CaughtOutcome>) -> Caught {
    match outcome {
        WEnum::Value(CaughtOutcome::Fits) => Caught::Fits,
        WEnum::Value(CaughtOutcome::Types) => Caught::Types,
        WEnum::Value(CaughtOutcome::Nameless) => Caught::Nameless,
        _ => Caught::GivenUp,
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
        // These are no part of the state: they are to be heard at once.
        let event = match event {
            Event::Key { key } => return state.shell_key(&key),
            Event::Caught { key, does, outcome } => return state.key_caught(&key, &does, caught(outcome)),
            event => event,
        };
        if link.hear(event) {
            state.on_backend_readable();
        }
    }
}

#[cfg(test)]
mod tests;
