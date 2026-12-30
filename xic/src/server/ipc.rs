//! What xic's shell is told of the state, and what it asked that the loop
//! must answer: the server's side of `xic_shell_v1`.

use layout::{Point, Size};
use wire::codec::{Error, Out};
use wire::proto::xic_shell_v1::{caught_outcome, ev, label_kind, mode_state, window_state};

use super::{ClientId, Cx, Data, Fault, Server};
use crate::desktop::binds::{Caught, Outcome};
use crate::shell::Kind;

mod info;

pub use info::{
    CardsInfo, ChoiceInfo, Label, ModesInfo, SettingInfo, Snapshot, WindowInfo, WorkspaceInfo,
};

/// The versions of `xic_shell_v1` that tell of the lock, and of settings.
const LOCKED_SINCE: u32 = 2;
const SETTINGS_SINCE: u32 = 3;
/// And what each setting is when nobody has changed it.
const DEFAULTS_SINCE: u32 = 5;
/// And of floating windows.
const FLOATING_SINCE: u32 = 4;
/// And of Alt+Tab's cards.
const CARDS_SINCE: u32 = 6;
/// And of the titles of an overview's windows, which go in several rows.
const ROWS_SINCE: u32 = 7;
/// And of where floating windows lie.
const PLACE_SINCE: u32 = 8;
const QUIET_SINCE: u32 = 9;
const RECORDING_SINCE: u32 = 10;
/// And of the panel being about sharing; before, it is about recording.
const SHARE_SINCE: u32 = 11;
/// And of recording sound alone; before, that has no name.
const SOUND_SINCE: u32 = 12;
/// And of keys of the shell's own.
const KEY_SINCE: u32 = 13;
/// And of a key it asked for.
const CAUGHT_SINCE: u32 = 17;
/// And of the sizes and rates its outputs offer.
const MODES_SINCE: u32 = 14;
/// And of minimized windows.
const MINIMIZED_SINCE: u32 = 15;
/// And of titlebars.
const TITLEBAR_SINCE: u32 = 15;

/// Longer titles and app ids are cut.
const MOST_TEXT: usize = 1024;

/// A setting the shell asked to be changed.
#[derive(Debug)]
pub struct Asked {
    pub client: ClientId,
    pub object: u32,
    pub name: String,
    pub value: String,
}

/// A bound `xic_shell_v1`.
#[derive(Debug, Clone, Copy)]
struct Listener {
    client: ClientId,
    object: u32,
    /// Not told anything yet.
    fresh: bool,
}

#[derive(Debug, Default)]
pub struct Ipc {
    listeners: Vec<Listener>,
    /// Something the server holds changed: a title, or who listens.
    dirty: bool,
    sets: Vec<Asked>,
    /// Who asked for the state as text.
    dumps: Vec<(ClientId, u32)>,
    /// What listeners were last told.
    told: Snapshot,
}

impl Ipc {
    pub fn touch(&mut self) {
        self.dirty = true;
    }

    pub fn listened(&self) -> bool {
        !self.listeners.is_empty()
    }

    /// The windows listeners know of.
    pub(super) fn told_windows(&self) -> impl Iterator<Item = &WindowInfo> {
        self.told.windows.iter()
    }

    /// Whether something here changed since the last look.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn ask_set(&mut self, client: ClientId, object: u32, name: &str, value: &str) {
        self.sets.push(Asked {
            client,
            object,
            name: name.to_owned(),
            value: value.to_owned(),
        });
    }

    pub fn take_sets(&mut self) -> Vec<Asked> {
        std::mem::take(&mut self.sets)
    }

    pub fn ask_dump(&mut self, client: ClientId, object: u32) {
        self.dumps.push((client, object));
    }

    pub fn take_dumps(&mut self) -> Vec<(ClientId, u32)> {
        std::mem::take(&mut self.dumps)
    }

    pub fn remove(&mut self, client: ClientId, object: Option<u32>) {
        let gone = |c: ClientId, o: u32| c == client && object.is_none_or(|wanted| wanted == o);
        self.listeners.retain(|l| !gone(l.client, l.object));
        self.dumps.retain(|&(c, o)| !gone(c, o));
        self.sets.retain(|s| !gone(s.client, s.object));
    }
}

impl Cx<'_> {
    /// A new listener: it hears everything at the next look.
    pub fn listen_to_ipc(&mut self, object: u32) {
        let client = self.client;
        self.shared.ipc.listeners.push(Listener {
            client,
            object,
            fresh: true,
        });
        self.shared.ipc.touch();
    }
}

/// Copies `from`, cut to what fits a message, reusing `into`'s memory.
fn cut(into: &mut String, from: &str) {
    let mut end = from.len().min(MOST_TEXT);
    while !from.is_char_boundary(end) {
        end -= 1;
    }
    into.clear();
    into.push_str(&from[..end]);
}

/// Sends the settings that differ from `old`'s, or all; whether any did.
fn tell_settings(
    cx: &mut Cx<'_>,
    object: u32,
    now: &Snapshot,
    old: Option<&Snapshot>,
) -> Result<bool, Fault> {
    let mut news = false;
    let tells_defaults = cx
        .objects
        .get(object)
        .is_some_and(|o| o.version >= DEFAULTS_SINCE);
    for s in &now.settings {
        let before = old.and_then(|o| o.settings.iter().find(|b| b.name == s.name));
        if before != Some(s) {
            news = true;
            cx.send(object, |out| {
                ev::setting(out, object, s.name, &s.value, s.takes, s.shape)
            })?;
            // It never changes: told once, with the first of its setting.
            if before.is_none() && tells_defaults {
                cx.send(object, |out| {
                    ev::setting_default(out, object, s.name, &s.default)
                })?;
            }
        }
    }
    Ok(news)
}

/// Sends the cards if they are not `old`'s, all of them; whether they were.
fn tell_cards(
    cx: &mut Cx<'_>,
    object: u32,
    now: &CardsInfo,
    old: Option<&CardsInfo>,
) -> Result<bool, Fault> {
    let same = old.map_or(now.output.is_empty(), |old| old == now);
    if !same {
        cx.send(object, |out| {
            ev::cards(out, object, &now.output, now.chosen)
        })?;
        for &(window, at) in &now.titles {
            cx.send(object, |out| {
                ev::card(
                    out, object, window, at.loc.x, at.loc.y, at.size.w, at.size.h,
                )
            })?;
        }
    }
    Ok(!same)
}

/// Sends what is asked of the user if it is not `old`'s; whether it was.
fn tell_choice(
    cx: &mut Cx<'_>,
    (object, version): (u32, u32),
    now: &ChoiceInfo,
    old: Option<&ChoiceInfo>,
) -> Result<bool, Fault> {
    if old.map_or(now.output.is_empty(), |old| old == now) {
        return Ok(false);
    }
    cx.send(object, |out| ev::choice(out, object, &now.output))?;
    for (label, at) in &now.labels {
        let (what, window, name) = match label {
            Label::Share(app) if version >= SHARE_SINCE => (label_kind::SHARE, 0, &**app),
            Label::Question | Label::Share(_) => (label_kind::QUESTION, 0, ""),
            Label::Screens => (label_kind::SCREENS, 0, ""),
            Label::Windows => (label_kind::WINDOWS, 0, ""),
            Label::Screen(name) => (label_kind::SCREEN, 0, &**name),
            Label::Area => (label_kind::AREA, 0, ""),
            Label::Sound if version < SOUND_SINCE => continue,
            Label::Sound => (label_kind::SOUND, 0, ""),
            Label::Window(window) => (label_kind::WINDOW, *window, ""),
            Label::Hint => (label_kind::HINT, 0, ""),
        };
        let (Point { x, y }, Size { w, h }) = (at.loc, at.size);
        cx.send(object, |out| {
            ev::label(out, object, what, window, name, x, y, w, h)
        })?;
    }
    Ok(true)
}

/// Sends what the outputs offer, of each whose modes are not `old`'s; whether
/// there was one.
fn tell_modes(
    cx: &mut Cx<'_>,
    object: u32,
    now: &[ModesInfo],
    old: Option<&[ModesInfo]>,
) -> Result<bool, Fault> {
    let known = |info: &ModesInfo| old.is_some_and(|old| old.contains(info));
    let mut news = false;
    for info in now.iter().filter(|info| !known(info)) {
        news = true;
        cx.send(object, |out| ev::modes(out, object, &info.output))?;
        for mode in &info.modes {
            let marks = [
                (mode.current, mode_state::CURRENT),
                (mode.usual, mode_state::USUAL),
            ];
            let state = marks.iter().filter(|m| m.0).fold(0, |all, m| all | m.1);
            let refresh = mode.refresh.cast_signed();
            cx.send(object, |out| {
                ev::mode(out, object, mode.size.w, mode.size.h, refresh, state)
            })?;
        }
    }
    Ok(news)
}

/// What changed of the windows: each one's event, its place if it floats,
/// and those that are gone. A place that changed alone is told alone, as
/// one is at every picture of a drag.
fn tell_windows(
    cx: &mut Cx<'_>,
    (object, version): (u32, u32),
    now: &[WindowInfo],
    old: Option<&[WindowInfo]>,
) -> Result<bool, Fault> {
    let mut news = false;
    let news_since = [
        (FLOATING_SINCE, window_state::FLOATING),
        (MINIMIZED_SINCE, window_state::MINIMIZED),
    ];
    let unknown = news_since.iter().filter(|(since, _)| version < *since);
    let known = unknown.fold(!0, |known, (_, bit)| known & !bit);
    let said = |w: &WindowInfo| (w.client, w.workspace, w.state & known);
    for w in now {
        let before = old.and_then(|o| o.iter().find(|b| b.number == w.number));
        if before.is_none_or(|b| said(b) != said(w) || b.app_id != w.app_id || b.title != w.title) {
            news = true;
            cx.send(object, |out| {
                ev::window(
                    out,
                    object,
                    w.number,
                    w.workspace,
                    w.state & known,
                    &w.app_id,
                    &w.title,
                )
            })?;
        }
        let moved = before.and_then(|b| b.place) != w.place;
        if let Some(at) = w.place.filter(|_| moved && version >= PLACE_SINCE) {
            news = true;
            cx.send(object, |out| {
                ev::place(
                    out, object, w.number, at.loc.x, at.loc.y, at.size.w, at.size.h,
                )
            })?;
        }
        let had = before.map_or((0, 0), |b| b.titlebar);
        if had != w.titlebar && version >= TITLEBAR_SINCE {
            news = true;
            let (wide, high) = w.titlebar;
            cx.send(object, |out| {
                ev::titlebar(out, object, w.number, wide, high)
            })?;
        }
    }
    for gone in old.into_iter().flatten() {
        if !now.iter().any(|w| w.number == gone.number) {
            news = true;
            cx.send(object, |out| ev::window_closed(out, object, gone.number))?;
        }
    }
    Ok(news)
}

/// Sends what of `now` differs from `old`, or all of it.
fn tell(cx: &mut Cx<'_>, object: u32, now: &Snapshot, old: Option<&Snapshot>) -> Result<(), Fault> {
    let mut news = old.is_none();
    for (at, w) in now.workspaces.iter().enumerate() {
        if old.and_then(|o| o.workspaces.get(at)) != Some(w) {
            news = true;
            let number = at as u32 + 1;
            cx.send(object, |out| {
                ev::workspace(out, object, number, &w.name, &w.output, w.state)
            })?;
        }
    }
    let version = cx.objects.get(object).map_or(0, |o| o.version);
    news |= tell_windows(
        cx,
        (object, version),
        &now.windows,
        old.map(|o| &o.windows[..]),
    )?;
    if old.map(|o| &o.focused_output) != Some(&now.focused_output) {
        news = true;
        cx.send(object, |out| {
            ev::focused_output(out, object, &now.focused_output)
        })?;
    }
    if version >= SETTINGS_SINCE {
        news |= tell_settings(cx, object, now, old)?;
    }
    if version >= LOCKED_SINCE && old.map_or(now.locked, |o| o.locked != now.locked) {
        news = true;
        let locked = u32::from(now.locked);
        cx.send(object, |out| ev::locked(out, object, locked))?;
    }
    if version >= QUIET_SINCE && old.map_or(now.quiet, |o| o.quiet != now.quiet) {
        news = true;
        let quiet = u32::from(now.quiet);
        cx.send(object, |out| ev::quiet(out, object, quiet))?;
    }
    if version >= RECORDING_SINCE && old.and_then(|o| o.recording) != now.recording {
        news = true;
        let on = u32::from(now.recording.is_some());
        let since = now.recording.unwrap_or(now.now);
        let past = now.now.saturating_sub(since).as_millis();
        let past = u32::try_from(past).unwrap_or(u32::MAX);
        cx.send(object, |out| ev::recording(out, object, on, past))?;
    }
    if version >= CARDS_SINCE {
        let rows = now.cards.overview && version < ROWS_SINCE;
        let none = CardsInfo::default();
        let cards = if rows { &none } else { &now.cards };
        news |= tell_cards(cx, object, cards, old.map(|o| &o.cards))?;
    }
    if version >= RECORDING_SINCE {
        news |= tell_choice(cx, (object, version), &now.choice, old.map(|o| &o.choice))?;
    }
    if version >= MODES_SINCE {
        news |= tell_modes(cx, object, &now.modes, old.map(|o| &o.modes[..]))?;
    }
    match news {
        true => cx.send(object, |out| ev::done(out, object)),
        false => Ok(()),
    }
}

impl Server {
    /// Fills in what the clients know of their windows.
    fn name_windows(&self, snapshot: &mut Snapshot) {
        for window in &mut snapshot.windows {
            let found = window.client.and_then(|at| {
                let x = self.client(at.client)?.resources.shell.get(at.xdg)?;
                match &x.kind {
                    Kind::Toplevel(t) => Some(t),
                    _ => None,
                }
            });
            cut(&mut window.app_id, found.map_or("xic", |t| &t.app_id));
            cut(&mut window.title, found.map_or("", |t| &t.title));
        }
    }

    /// Whether the screen came to be locked, or stopped, since the listeners
    /// were told.
    pub fn lock_news(&self) -> bool {
        self.shared.lock.hidden() != self.shared.ipc.told.locked
    }

    /// Tells the listeners how the state is now; `snapshot` gets the memory
    /// of the one before.
    pub fn publish(&mut self, snapshot: &mut Snapshot) {
        self.name_windows(snapshot);
        snapshot.locked = self.shared.lock.hidden();
        let old = std::mem::take(&mut self.shared.ipc.told);
        for at in 0..self.shared.ipc.listeners.len() {
            let Some(listener) = self.shared.ipc.listeners.get_mut(at) else {
                break;
            };
            let fresh = std::mem::take(&mut listener.fresh);
            let (client, object) = (listener.client, listener.object);
            let since = (!fresh).then_some(&old);
            self.on_client(client, |cx| tell(cx, object, snapshot, since));
        }
        self.shared.ipc.told = std::mem::replace(snapshot, old);
    }

    /// Tells the listeners that this key of theirs was pressed.
    pub fn tell_key(&mut self, key: &str) {
        self.tell_all_since(KEY_SINCE, |out, object| ev::key(out, object, key));
    }

    /// Tells the listeners what became of waiting for a key.
    pub fn tell_caught(&mut self, caught: &Caught) {
        let key = caught.key.map_or(String::new(), |key| key.to_string());
        let outcome = match caught.outcome {
            Outcome::Fits => caught_outcome::FITS,
            Outcome::Types => caught_outcome::TYPES,
            Outcome::Nameless => caught_outcome::NAMELESS,
            Outcome::GivenUp => caught_outcome::GIVEN_UP,
        };
        self.tell_all_since(CAUGHT_SINCE, |out, object| {
            ev::caught(out, object, &key, caught.does, outcome)
        });
    }

    /// Sends the listeners of this version or a later one an event that is no
    /// part of the state.
    fn tell_all_since(&mut self, since: u32, event: impl Fn(&mut Out, u32) -> Result<(), Error>) {
        for Listener { client, object, .. } in self.shared.ipc.listeners.clone() {
            self.on_client(client, |cx| {
                let version = cx.objects.get(object).map_or(0, |o| o.version);
                match version >= since {
                    true => cx.send(object, |out| event(out, object)),
                    false => Ok(()),
                }
            });
        }
    }

    /// Tells a shell that what it set means nothing.
    pub fn refuse_set(&mut self, asked: &Asked, why: &str) {
        self.on_client(asked.client, |cx| match cx.resources.data(asked.object) {
            Data::XicShell => cx.send(asked.object, |out| {
                ev::refused(out, asked.object, &asked.name, why)
            }),
            _ => Ok(()),
        });
    }

    /// Hands a listener the state as text, in a file of its own.
    pub fn send_dump(
        &mut self,
        (client, object): (ClientId, u32),
        text: std::os::fd::OwnedFd,
        size: u32,
    ) {
        self.on_client(client, |cx| match cx.resources.data(object) {
            Data::XicShell => cx.send(object, |out| ev::dumped(out, object, text, size)),
            _ => Ok(()),
        });
    }
}
