//! The protocol server: the clients, their objects and what every client
//! shares. It decodes requests and hands them to `handlers`; it does not wait
//! for sockets (`event_loop` does) and knows no protocol beyond `wl_display`
//! errors and object lifetimes.

mod activation;
mod answers;
pub mod capture;
mod client;
mod clocks;
mod configure;
mod constraints;
mod context;
mod cursor;
mod cursor_pictures;
mod dmabuf;
mod drag;
mod effects;
mod error;
mod foreign;
pub mod frame_trace;
mod game;
mod gestures;
mod grab;
mod idle;
mod input;
mod invariants;
mod ipc;
pub mod kept_pictures;
mod layers;
mod lent;
mod listing;
mod lock;
mod management;
mod objects;
mod outputs;
mod paint;
mod pinned;
mod pixels;
mod places;
mod popups;
mod power;
mod presentation;
mod queue;
mod reading;
pub mod registry;
mod remains;
mod remembered;
mod resources;
mod screens;
mod scroll;
mod seat;
mod selection;
mod shared;
mod sync;
mod visit;
mod windows;
mod wishes;

use std::os::fd::OwnedFd;
use std::time::Duration;

use wire::conn::{Conn, Fill, Flush};

use crate::surface::dmabuf::Offered;

pub use crate::handles::{Handle, Slots};
pub use activation::{REFUSED, TOKEN_LIFETIME, Tokens};
pub use answers::{Answer, Answers};
pub use client::Client;
pub use clocks::Clocks;
pub use constraints::{Constraint, Dismissed, Grip, Held, Inhibitor, Motion};
pub use context::Cx;
pub use cursor::{Cursor, shape_name};
pub use cursor_pictures::CursorPictures;
pub use dmabuf::Offer;
pub use drag::{Actions, Dnd, DragIcon, HostDrag, Reply};
pub use error::Fault;
pub use foreign::{Foreign, MOST_FOREIGN};
pub(crate) use frame_trace::wait_name;
pub use grab::{Grabs, NotGrabbed};
pub use idle::{Idle, Inhibition, Notification};
pub use input::{Hit, REPEAT, Seat, Under};
pub use ipc::{
    Asked, CardsInfo, ChoiceInfo, Ipc, Label, ModesInfo, SettingInfo, Snapshot, WindowInfo,
    WorkspaceInfo,
};
pub use layers::pictures::Picture;
pub use layers::{LayerSurface, Layers, Wanted};
pub use lent::Lent;
pub use lock::{Lock, LockRef, LockSurface};
pub use management::{Choice, Configured, Draft, Told};
pub use objects::{DISPLAY, MAX_SERVER_OBJECTS, NewIdError, Object, Objects, SERVER_ID};
pub use outputs::{Output, OutputInfo, Outputs};
pub use pixels::ClientPixels;
pub use presentation::Shown;
pub use queue::{Queue, Waits};
pub use registry::{Global, Trust};
pub use remains::Remains;
pub use remembered::Whose;
pub use resources::{Data, Request, Resources};
pub use screens::OUTPUT_VERSION;
pub use selection::{Board, Boards, Clipboard, HostOrder, MOST_TYPES, Origin, Owner, Selection};
pub use shared::{NewSizes, Shared};
pub use sync::{Imported, MOST_TIMELINES, Synced};
pub use visit::Visit;
pub use windows::PING_TIMEOUT;
pub use wishes::{About, Order, ShellWish, WindowRef, Wish, app_hash};

use crate::backend::drm_node::DrmNode;
use crate::backend::fence::Fences;
use crate::config;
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
                proxy: None,
                rules: &[],
                effects: Default::default(),
                serial: 0,
                inputs: 0,
                now: Duration::ZERO,
                happened: None,
                stamped: Duration::ZERO,
                wishes: Vec::new(),
                focused_output: None,
                new_window: NewSizes::default(),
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
                process: std::process::id(),
                changed: false,
                told_anew: false,
                dmabuf: None,
                captures: Default::default(),
                fences: Fences::default(),
                answers: Answers::default(),
                timelines: None,
                imports: 0,
                importer: None,
                tokens: Tokens::default(),
                foreign: Foreign::default(),
                cursor: Cursor::Default,
                cursor_changed: false,
                paced: false,
                on_border: false,
                cursor_pictures: Default::default(),
                kept_pictures: Default::default(),
                held: None,
                dismissed: None,
                warp: None,
                pin: Default::default(),
                frames: 0,
                reading: false,
                composed: 0,
                clocks: Default::default(),
                remains: Remains::default(),
                popup_fades: popups::PopupFades::default(),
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

    /// Takes another process for xic's own: tests' clients connect from the
    /// one that runs the server.
    #[doc(hidden)]
    pub fn be_process(&mut self, process: u32) {
        self.shared.process = process;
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

    /// The client came by this start of the windows opened again.
    pub fn started(&mut self, id: ClientId, start: u32) {
        if let Some(client) = self.clients.get_mut(id) {
            client.resources.start = Some(start);
        }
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
        self.settle_press_drag();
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
        let Some(mut client) = self.clients.remove(id) else {
            return;
        };
        self.departed.push(client.number);
        let wishes = &mut self.shared.wishes;
        let blur = self.shared.effects.blur();
        let remains = &mut self.shared.remains;
        remains.client_gone(id, &mut client, blur, wishes);
        if self.shared.focus.is_some_and(|f| f.client == id) {
            self.shared.focus = None;
        }
        // The pointer is over nothing now, so no later move off this client
        // gives it its usual look again: whatever it asked for, none or a
        // shape, ends here. Ours, as a window is dragged, stays.
        let pointed = self.shared.seat.pointer.is_some_and(|u| u.hit.client == id);
        if pointed {
            self.shared.seat.pointer = None;
        }
        self.shared.changed = true;
        self.shared.lock.gone(id);
        self.shared.foreign.gone(id);
        self.shared.layers.gone(id);
        self.shared.ipc.remove(id, None);
        self.shared.keyboard = self.shared.keyboard.filter(|k| k.0 != id);
        self.shared.menu = self.shared.menu.filter(|m| m.0 != id);
        self.shared.grabs.gone(id);
        self.shared.captures.gone(id);
        if self.shared.held.is_some_and(|h| h.client == id) {
            self.shared.held = None;
        }
        let drawn = matches!(self.shared.cursor, Cursor::Surface { client, .. } if client == id);
        if drawn || pointed && !self.shared.paced {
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
            // `Client::dispatch` keeps these.
            Fault::Later => return,
        }
        self.remove(id);
    }

    /// Panics if the server state is inconsistent.
    pub fn check_invariants(&self) {
        invariants::check(self);
    }
}
