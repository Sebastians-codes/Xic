//! The protocol server: the clients, their objects and what every client
//! shares. It decodes requests and hands them to `handlers`; it does not wait
//! for sockets (`event_loop` does) and knows no protocol beyond `wl_display`
//! errors and object lifetimes.

mod activation;
mod answers;
mod client;
mod configure;
mod constraints;
mod context;
mod cursor;
mod dmabuf;
mod drag;
mod effects;
mod error;
mod grab;
mod idle;
mod input;
mod invariants;
mod ipc;
mod layers;
mod lock;
mod management;
mod objects;
mod outputs;
mod paint;
mod pixels;
mod presentation;
mod reading;
pub mod registry;
mod resources;
mod screens;
mod seat;
mod selection;
mod sync;
mod visit;
mod windows;
mod wishes;

use std::fs::File;
use std::os::fd::OwnedFd;
use std::time::Duration;

use wire::conn::{Conn, Fill, Flush};

use crate::surface::dmabuf::Offered;
use crate::surface::timing;

pub use crate::handles::{Handle, Slots};
pub use activation::{REFUSED, TOKEN_LIFETIME, Tokens};
pub use answers::{Answer, Answers};
pub use client::Client;
pub use constraints::{Constraint, Dismissed, Grip, Held, Inhibitor, Motion};
pub use context::Cx;
pub use cursor::Cursor;
pub use dmabuf::Offer;
pub use drag::{Actions, Dnd, Reply};
pub use error::Fault;
pub use grab::{Grabs, NotGrabbed};
pub use idle::{Idle, Inhibition, Notification};
pub use input::{Hit, REPEAT, Seat, Under};
pub use ipc::{Asked, Ipc, SettingInfo, Snapshot, WindowInfo, WorkspaceInfo};
pub use layers::{LayerSurface, Layers, Wanted};
pub use lock::{Lock, LockRef, LockSurface};
pub use management::{Choice, Draft, Told};
pub use objects::{DISPLAY, MAX_SERVER_OBJECTS, NewIdError, Object, Objects, SERVER_ID};
pub use outputs::{Output, OutputInfo, Outputs};
pub use pixels::ClientPixels;
pub use presentation::Shown;
pub use registry::{Global, Trust};
pub use resources::{Data, Hold, Request, Resources, Waits};
pub use screens::OUTPUT_VERSION;
pub use selection::{Board, Boards, Clipboard, HostOrder, MOST_TYPES, Origin, Owner, Selection};
pub use sync::{Imported, MOST_TIMELINES, Synced};
pub use visit::Visit;
pub use windows::PING_TIMEOUT;
pub use wishes::{Order, ShellWish, WindowRef, Wish};

use crate::backend::drm_node::DrmNode;
use crate::backend::fence::{Fences, Timelines};
use crate::config;
use crate::handlers;
use crate::log::Level;

pub type ClientId = Handle<Client>;

#[derive(Debug)]
pub struct Settings {
    pub globals: &'static [Global],
    pub outgoing_cap: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            globals: registry::GLOBALS,
            outgoing_cap: config::OUTGOING_CAP,
        }
    }
}

/// What requests of every client may read and change.
#[derive(Debug)]
pub struct Shared {
    pub globals: &'static [Global],
    pub effects: effects::Effects,
    serial: u32,
    /// How many input events have had a serial.
    inputs: u32,
    /// The time of the last clock input.
    pub now: Duration,
    /// What clients' windows have asked of whatever arranges them.
    pub wishes: Vec<Wish>,
    /// The monitor's size; `(0, 0)` until there is one.
    pub screen: (i32, i32),
    /// The size a window opened now would get; `(0, 0)` if unknown.
    pub new_window_size: (i32, i32),
    /// The window with keyboard focus.
    pub focus: Option<WindowRef>,
    pub outputs: Outputs,
    /// The keymap keyboards are given, and its size.
    pub keymap: Option<(File, u32)>,
    pub seat: Seat,
    /// The drag going on, and the drop being fetched.
    pub dnd: Dnd,
    pub dnd_actions: Actions,
    /// What drag targets said, until their sources are told.
    pub dnd_replies: Vec<(ClientId, u32, Reply)>,
    /// Data sources destroyed since the last look.
    pub gone_sources: Vec<(ClientId, u32)>,
    /// The session lock.
    pub lock: Lock,
    pub layers: Layers,
    pub idle: Idle,
    pub ipc: Ipc,
    /// A surface that has the keyboard instead of any window.
    pub keyboard: Option<(ClientId, u32)>,
    /// The grabbing popup that has the keyboard in place of its window,
    /// which keeps the focus.
    pub menu: Option<(ClientId, u32)>,
    pub grabs: Grabs,
    /// Who has the selections.
    pub boards: Boards,
    /// Some surface may show something new since the last picture.
    pub changed: bool,
    /// What clients may share as dmabufs; `None` without a renderer for it.
    pub dmabuf: Option<Offer>,
    /// Whether clients' buffers are ready.
    pub fences: Fences,
    /// What recordings keep of what was asked of the system.
    pub answers: Answers,
    /// Clients' synchronization timelines; `None` without a GPU for them.
    pub timelines: Option<Timelines>,
    /// How many dmabufs have been made: their serials.
    pub imports: u64,
    pub tokens: Tokens,
    /// What the pointer should look like, and whether that changed.
    pub cursor: Cursor,
    pub cursor_changed: bool,
    /// The pointer constraint in force.
    pub held: Option<Held>,
    /// The client the user took the pointer back from: nothing of it takes
    /// hold again until they click on it, or move the pointer away from it.
    pub dismissed: Option<Dismissed>,
    /// Where the pointer is to be moved to: what an unlocked client hinted.
    pub warp: Option<(i32, i32)>,
    /// Counts the frames shown.
    pub frames: u64,
    /// A frame is reading clients' dmabufs and nothing carries its fence to
    /// them.
    pub reading: bool,
    /// The number of the latest picture made for a display that says when it
    /// shows them; 0 if none was.
    pub composed: u64,
    /// The latest refresh it showed one at, and the nanoseconds between two.
    pub display: Option<(Duration, u32)>,
    /// How long after being made it shows them.
    pub latency: timing::Latency,
}

impl Shared {
    /// Whether a global is there to be had.
    pub fn offers(&self, iface: wire::proto::Iface) -> bool {
        use wire::proto::Iface;
        match iface {
            Iface::ZwpLinuxDmabufV1 => self.dmabuf.is_some(),
            // Explicit synchronization covers dmabufs only.
            Iface::WpLinuxDrmSyncobjManagerV1 => self.dmabuf.is_some() && self.timelines.is_some(),
            _ => true,
        }
    }

    /// When a commit not to be shown before `target` may take effect.
    pub fn release_at(&self, target: Duration) -> Duration {
        timing::release_for(target, self.display, self.latency.refreshes())
    }

    pub fn next_serial(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }

    /// A serial for an input event; see [`Visit`].
    fn next_input_serial(&mut self) -> u32 {
        self.inputs = self.inputs.wrapping_add(1) & (u32::MAX >> 1);
        visit::input_serial(self.inputs)
    }
}

#[derive(Debug)]
pub struct Server {
    /// Buffers a frame still being drawn copies from.
    pinned: Vec<(ClientId, crate::surface::BufferId)>,
    /// Reused while drawing: pixels of one row.
    line: Vec<u32>,
    clients: Slots<Client>,
    /// Where the desktop last put the keyboard; the lock comes first.
    arranged: Option<WindowRef>,
    /// How many clients have ever connected.
    connected: u64,
    /// The numbers of those removed since they were last taken.
    departed: Vec<u64>,
    pub shared: Shared,
}

impl Server {
    pub fn new(globals: &'static [Global]) -> Self {
        Server {
            pinned: Vec::new(),
            clients: Slots::default(),
            arranged: None,
            connected: 0,
            departed: Vec::new(),
            shared: Shared {
                globals,
                effects: Default::default(),
                serial: 0,
                inputs: 0,
                now: Duration::ZERO,
                wishes: Vec::new(),
                screen: (0, 0),
                new_window_size: (0, 0),
                focus: None,
                outputs: Outputs::default(),
                keymap: None,
                seat: Seat::default(),
                boards: Boards::default(),
                lock: Lock::default(),
                layers: Layers::default(),
                idle: Idle::default(),
                ipc: Ipc::default(),
                keyboard: None,
                menu: None,
                grabs: Grabs::default(),
                dnd: Dnd::default(),
                dnd_actions: Actions::default(),
                dnd_replies: Vec::new(),
                gone_sources: Vec::new(),
                changed: false,
                dmabuf: None,
                fences: Fences::default(),
                answers: Answers::default(),
                timelines: None,
                imports: 0,
                tokens: Tokens::default(),
                cursor: Cursor::Default,
                cursor_changed: false,
                held: None,
                dismissed: None,
                warp: None,
                frames: 0,
                reading: false,
                composed: 0,
                display: None,
                latency: timing::Latency::default(),
            },
            line: Vec::new(),
        }
    }

    /// From now on clients may share dmabufs of these formats, allocated on
    /// this node: for clients that ask for the globals after this.
    pub fn offer_dmabuf(&mut self, node: DrmNode, formats: Vec<Offered>) {
        match Offer::new(node, formats) {
            Ok(offer) => self.shared.dmabuf = Some(offer),
            Err(error) => crate::log!(Level::Warn, "no dmabufs for clients: {error}"),
        }
    }

    pub fn add(&mut self, conn: Conn, trust: Trust) -> ClientId {
        self.connected += 1;
        self.clients
            .insert(Client::new(self.connected, conn, trust))
    }

    pub fn clients(&self) -> impl Iterator<Item = (ClientId, &Client)> {
        self.clients.iter()
    }

    pub fn client(&self, id: ClientId) -> Option<&Client> {
        self.clients.get(id)
    }

    /// Reads once from a client's socket. A client that closed or cannot be
    /// read is gone afterwards.
    pub fn read(&mut self, id: ClientId) -> Option<Fill> {
        match self.clients.get_mut(id)?.conn.fill() {
            Ok(fill) => {
                if fill == Fill::Closed {
                    self.remove(id);
                }
                Some(fill)
            }
            Err(error) => {
                self.fail(id, error.into());
                None
            }
        }
    }

    /// Hands a client bytes and descriptors as if its socket had delivered
    /// them, and runs its requests: for replaying.
    pub fn feed(&mut self, id: ClientId, bytes: &[u8], fds: Vec<OwnedFd>) {
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        match client.conn.inject(bytes, fds) {
            Ok(()) => self.dispatch(id),
            Err(error) => self.fail(id, error.into()),
        }
    }

    /// Runs every complete request a client has sent.
    pub fn dispatch(&mut self, id: ClientId) {
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        if let Err(fault) = client.dispatch(id, &mut self.shared) {
            self.fail(id, fault);
        }
    }

    /// What a client's held commit waited for has happened: it takes effect,
    /// unless it has to wait again, and what the client sent after it runs.
    pub fn resume(&mut self, id: ClientId) {
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        let Some(hold) = client.resources.hold.take() else {
            return;
        };
        let committed = client.with_cx(id, &mut self.shared, |cx| {
            handlers::wl_surface::commit(cx, hold.object, hold.surface)
        });
        match committed {
            Ok(()) => self.dispatch(id),
            Err(fault) => self.fail(id, fault),
        }
    }

    /// When the held commit of `client` may take effect, if it waits for a
    /// time.
    fn release_time(&self, client: &Client) -> Option<Duration> {
        let hold = client.resources.hold.as_ref()?;
        let surfaces = &client.resources.surfaces;
        // Out of sight, no time brings it on.
        let timed = matches!(hold.wait, Waits::Time) && !surfaces.parked(hold.surface);
        let target = surfaces.timed(hold.surface).filter(|_| timed)?;
        Some(self.shared.release_at(target))
    }

    /// When the first commit waiting for its time is due.
    pub fn commit_deadline(&self) -> Option<Duration> {
        let due = self.clients().filter_map(|(_, c)| self.release_time(c));
        due.min()
    }

    /// Resumes the clients whose commits waited for a barrier that stands no
    /// more, or for a time that has come.
    pub fn release_waits(&mut self) {
        for index in 0..self.clients.capacity() {
            let Some(id) = self.clients.handle_at(index) else {
                continue;
            };
            let now = self.shared.now;
            let free = self.clients.get(id).is_some_and(|c| {
                let hold = c.resources.hold.as_ref();
                hold.is_some_and(|h| match h.wait {
                    Waits::Barrier => !c.resources.surfaces.barred(h.surface),
                    Waits::Time => {
                        let parked = c.resources.surfaces.parked(h.surface);
                        !parked && self.release_time(c).is_none_or(|due| due <= now)
                    }
                    Waits::Fence(_) => false,
                })
            });
            if free {
                self.resume(id);
            }
        }
    }

    /// Whatever displays a client's surface says whether it is in sight.
    pub fn set_shown(&mut self, id: ClientId, surface: u32, shown: bool) {
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        let resources = &mut client.resources;
        let found = resources.surface(surface);
        if let Some(surface) = found.and_then(|s| resources.surfaces.get_mut(s)) {
            surface.shown = shown;
        }
    }

    pub fn flush(&mut self, id: ClientId) {
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        if let Err(error) = client.conn.flush() {
            crate::log!(Level::Debug, "client lost while writing: {error}");
            self.remove(id);
        }
    }

    pub fn flush_all(&mut self) {
        for index in 0..self.clients.capacity() {
            if let Some(id) = self.clients.handle_at(index) {
                self.flush(id);
            }
        }
    }

    /// Forgets a client; its windows are gone with it.
    pub fn remove(&mut self, id: ClientId) {
        let Some(client) = self.clients.remove(id) else {
            return;
        };
        self.departed.push(client.number);
        for (xdg, x) in client.resources.shell.iter() {
            if x.mapped && matches!(x.kind, crate::shell::Kind::Toplevel(_)) {
                let window = WindowRef { client: id, xdg };
                self.shared.wishes.push(Wish::Unmapped(window));
            }
        }
        if self.shared.focus.is_some_and(|f| f.client == id) {
            self.shared.focus = None;
        }
        if self.shared.seat.pointer.is_some_and(|u| u.hit.client == id) {
            self.shared.seat.pointer = None;
        }
        self.shared.changed = true;
        self.shared.lock.gone(id);
        self.shared.layers.gone(id);
        self.shared.ipc.remove(id, None);
        self.shared.keyboard = self.shared.keyboard.filter(|k| k.0 != id);
        self.shared.menu = self.shared.menu.filter(|m| m.0 != id);
        self.shared.grabs.gone(id);
        if self.shared.held.is_some_and(|h| h.client == id) {
            self.shared.held = None;
        }
        if matches!(self.shared.cursor, Cursor::Surface { client, .. } if client == id) {
            self.reset_cursor();
        }
        self.selection_gone(id, None);
        self.drag_gone(id, None);
    }

    /// The numbers of the clients removed since the last call.
    pub fn departed(&mut self) -> std::vec::Drain<'_, u64> {
        self.departed.drain(..)
    }

    /// Ends one client: tells it why if that is a protocol error, flushes
    /// what the socket takes, and disconnects. Others are not touched.
    fn fail(&mut self, id: ClientId, fault: Fault) {
        let Some(client) = self.clients.get_mut(id) else {
            return;
        };
        match &fault {
            Fault::Protocol {
                object,
                code,
                message,
            } => {
                crate::log!(Level::Warn, "protocol error on @{object}: {message}");
                client.post_error(*object, *code, message);
                // Best effort: the client is dropped whatever happens.
                if matches!(client.conn.flush(), Ok(Flush::Pending) | Err(_)) {
                    crate::log!(Level::Debug, "the error could not be delivered");
                }
            }
            Fault::Lost(why) => crate::log!(Level::Warn, "dropping a client: {why}"),
        }
        self.remove(id);
    }

    /// Panics if the server state is inconsistent.
    pub fn check_invariants(&self) {
        invariants::check(self);
    }
}
