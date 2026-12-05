//! What xic's shell is told of the state, and what it asked that the loop
//! must answer: the server's side of `xic_shell_v1`.

use wire::proto::xic_shell_v1::ev;

use super::{ClientId, Cx, Data, Fault, Server, WindowRef};
use crate::shell::Kind;

/// The version of `xic_shell_v1` that tells of the lock.
const LOCKED_SINCE: u32 = 2;

/// Longer titles and app ids are cut.
const MOST_TEXT: usize = 1024;

/// A workspace as the shell is to see it. Its number is its place in the
/// list, from 1.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WorkspaceInfo {
    pub name: String,
    pub output: String,
    pub state: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub number: u32,
    /// Whose, for its title; `None` for a window of xic's own.
    pub client: Option<WindowRef>,
    pub workspace: u32,
    pub state: u32,
    pub app_id: String,
    pub title: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub workspaces: Vec<WorkspaceInfo>,
    /// Oldest first.
    pub windows: Vec<WindowInfo>,
    pub focused_output: String,
    /// The screen is locked and has been seen to be.
    pub locked: bool,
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

    /// Whether something here changed since the last look.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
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
    for w in &now.windows {
        let before = old.and_then(|o| o.windows.iter().find(|b| b.number == w.number));
        if before != Some(w) {
            news = true;
            cx.send(object, |out| {
                ev::window(
                    out,
                    object,
                    w.number,
                    w.workspace,
                    w.state,
                    &w.app_id,
                    &w.title,
                )
            })?;
        }
    }
    for gone in old.iter().flat_map(|o| &o.windows) {
        if !now.windows.iter().any(|w| w.number == gone.number) {
            news = true;
            cx.send(object, |out| ev::window_closed(out, object, gone.number))?;
        }
    }
    if old.map(|o| &o.focused_output) != Some(&now.focused_output) {
        news = true;
        cx.send(object, |out| {
            ev::focused_output(out, object, &now.focused_output)
        })?;
    }
    let hears_lock = cx
        .objects
        .get(object)
        .is_some_and(|o| o.version >= LOCKED_SINCE);
    if hears_lock && old.map_or(now.locked, |o| o.locked != now.locked) {
        news = true;
        let locked = u32::from(now.locked);
        cx.send(object, |out| ev::locked(out, object, locked))?;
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
