//! The one loop: it waits in `poll()` and turns what happened into inputs.
//! Every input to the server and the desktop enters through
//! `EventLoop::input`, so that recording and replay have a single place to
//! hook. What it waits for is a fixed table of sources (`sources`).
//! Single-threaded, and with nothing to do it sleeps: it limits a wait only
//! while a source is due.

mod arrange;
mod backend;
mod capture;
mod children;
mod control;
pub mod devices;
mod ending;
mod frames;
pub mod hardware;
mod host;
mod ipc;
mod monitors;
mod night;
mod pointer_picture;
mod portal;
mod programs;
mod recording;
mod restart;
mod seat;
mod shot;
mod signals;
mod sources;
mod told;
mod traced;
mod tty;
mod xwayland;

use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use wire::conn::Conn;

use crate::backend::Event;
use crate::backend::drm_node::DrmNode;
use crate::backend::fence::{Fake, Fences, Timelines};
use crate::backend::headless::Headless;
use crate::backend::listener::Listener;
use crate::backend::nested::{FromHost, Nested};
use crate::backend::poll::PollSet;
use crate::backend::portal::PortalSocket;
use crate::backend::random::Random;
use crate::backend::signals::Signals;
use crate::backend::spawn::Spawner;
use crate::desktop::{self, Desktop, Plug};
use crate::input::bindings::Spawn;
use crate::log::Level;
use crate::record::{Record, Recorder};
use crate::render::scene::Scene;
use crate::render::vulkan::ahead::Importer;
use crate::server::{
    Answers, Board, ClientId, HostDrag, Order, Server, Settings, Snapshot, Trust, Wish,
};
use crate::surface::dmabuf::Offered;
use crate::wakeups::Wakeups;
use backend::Backend;

/// Everything that can happen to the server.
#[derive(Debug)]
pub enum Input {
    Connected(Box<Conn>, Trust),
    Readable(ClientId),
    Writable(ClientId),
    /// The clock moved to this time.
    Clock(Duration),
    /// The time something was waiting for has come.
    Due,
    /// The nested backend's host has something for us.
    Host,
    /// A backend reports input, or of its own monitor.
    Backend(Event),
    /// The same of a monitor it plugged in.
    Monitor(u32, Event),
    /// A backend has a monitor besides its own, or changed one.
    Plug(Box<Plug>),
    /// It is gone.
    Unplug(u32),
    /// The screen is covered from now on, until a locker takes it over and
    /// unlocks.
    Cover,
    /// The window rules of the config are looked up from now on.
    Rules,
    /// A frame was shown.
    Frame,
    /// The backend has a keymap, of this size, for our clients.
    Keymap(OwnedFd, u32),
    /// What a client's held commit waits for has happened.
    Ready(ClientId),
    /// A client's surface came into sight or left it.
    Shown {
        client: ClientId,
        surface: u32,
        shown: bool,
    },
    /// The host's selection is now something of these types, or nothing.
    HostSelection(Board, Option<Vec<String>>),
    /// The host wants what our clients copied, written into the descriptor.
    HostWants(Board, String, OwnedFd),
    /// What the host said of a drag across our window.
    HostDrag(HostDrag),
    /// `xic set` changed a setting.
    Set {
        key: String,
        value: String,
    },
    /// Whether what draws the monitor can blur: only then are clients offered
    /// it.
    RendererBlurs(bool),
    /// Randomness for an activation token.
    Entropy([u8; 16]),
    /// A replayed client sent this.
    Bytes(ClientId, Vec<u8>, Vec<OwnedFd>),
    /// A replayed client's connection ended.
    Gone(ClientId),
    /// The client stands for many programs: X11's satellite.
    Proxy(ClientId),
}

pub struct EventLoop {
    server: Server,
    backend: Backend,
    desktop: Desktop,
    /// Reused every turn, as are what was shown and on which monitors.
    scene: Scene,
    showed: Vec<frames::Showed>,
    /// Reused: loans of clients' buffers that are over.
    returned: Vec<crate::server::Lent>,
    numbers: Vec<u32>,
    /// What the display said of which monitor; reused.
    displayed: Vec<(u32, Event)>,
    heard: Vec<Event>,
    /// Where tokens' randomness comes from; a replay brings its own.
    random: Option<Random>,
    from_host: Vec<FromHost>,
    /// Reused for passing a client's cursor on.
    cursor_pixels: Vec<u32>,
    /// Reused while passing wishes and orders between server and desktop.
    wishes: Vec<Wish>,
    orders: Vec<Order>,
    /// What the last arranging left, to do no more than has changed.
    rest: arrange::Rest,
    spawns: Vec<Spawn>,
    spawner: Spawner,
    /// The version of the monitors the clients were last told.
    told_monitors: u64,
    listener: Option<Listener>,
    /// How we draw the pointer; `None` where a host does, or nothing is.
    drawing: Option<pointer_picture::Drawing>,
    asked: control::Asked,
    traced: Option<traced::Traced>,
    xwayland: xwayland::Xwayland,
    /// When to panic, if the way back to the terminal is to be proven.
    panic_at: Option<Duration>,
    programs: programs::Programs,
    portal: Option<PortalSocket>,
    night: night::Clock,
    capturing: capture::Capturing,
    shooting: shot::Shooting,
    leaving: children::Leaving,
    /// The signals that end us, once taken.
    signals: Option<Signals>,
    /// What we could not go on from.
    failed: Option<io::Error>,
    /// Reused for what the shell is told.
    snapshot: Snapshot,
    /// Pictures waiting for clients told to draw.
    told: told::Told,
    /// Set while accepting fails, to the number of clients there were: the
    /// socket is not watched until something may have changed.
    refusing: Option<usize>,
    settings: Settings,
    /// `None` unless recording, which then costs a branch.
    recorder: Option<Recorder>,
    wakeups: Wakeups,
    /// The session and device messages, on hardware.
    hardware: Option<Box<hardware::Hardware>>,
    /// Reused every turn: the sockets watched, and whose each one is.
    polled: PollSet,
    /// The entry of the first input device among those.
    first_device: usize,
    watched: Vec<(ClientId, bool)>,
    /// And those whose commits wait for a fence, in the order those are
    /// watched.
    held: Vec<ClientId>,
    /// The input latency trace, written each turn while asked for.
    latency: crate::latency::Trace,
}

impl EventLoop {
    pub fn headless(settings: Settings) -> Self {
        Self::headless_with(settings, desktop::Options::default())
    }

    pub fn headless_with(settings: Settings, options: desktop::Options) -> Self {
        let backend = Backend::Headless(Headless::default());
        Self::new(settings, backend, options)
    }

    /// Writes every input from now on to a new file at `path`. A replay
    /// starts from nothing, so call this before the first input.
    pub fn record_to(&mut self, path: &Path) -> io::Result<()> {
        self.recorder = Some(Recorder::create(path, self.desktop.options())?);
        self.server.shared.answers = Answers::Kept(Vec::new());
        Ok(())
    }

    /// Runs in a window of the compositor behind `nested`.
    pub fn nested(settings: Settings, nested: Nested, options: desktop::Options) -> Self {
        Self::new(settings, Backend::Nested(Box::new(nested)), options)
    }

    fn new(settings: Settings, backend: Backend, options: desktop::Options) -> Self {
        let spawner = match backend {
            Backend::Headless(_) => Spawner::Keep(Vec::new()),
            Backend::Nested(_) | Backend::Tty(_) => Spawner::Run,
        };
        EventLoop {
            drawing: None,
            spawns: Vec::new(),
            spawner,
            server: Server::new(settings.globals),
            backend,
            desktop: Desktop::new(options),
            scene: Scene::default(),
            showed: Vec::new(),
            returned: Vec::new(),
            numbers: Vec::new(),
            displayed: Vec::new(),
            heard: Vec::new(),
            random: None,
            from_host: Vec::new(),
            cursor_pixels: Vec::new(),
            wishes: Vec::new(),
            orders: Vec::new(),
            rest: Default::default(),
            told_monitors: 0,
            listener: None,
            asked: Default::default(),
            traced: None,
            xwayland: Default::default(),
            panic_at: None,
            programs: Default::default(),
            portal: None,
            night: Default::default(),
            capturing: Default::default(),
            shooting: Default::default(),
            leaving: Default::default(),
            signals: None,
            failed: None,
            snapshot: Default::default(),
            told: Default::default(),
            refusing: None,
            settings,
            recorder: None,
            wakeups: Wakeups::default(),
            hardware: None,
            polled: PollSet::keeping(),
            first_device: 0,
            watched: Vec::new(),
            held: Vec::new(),
            latency: Default::default(),
        }
    }

    pub fn server(&self) -> &Server {
        &self.server
    }

    pub fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    /// Offers clients dmabufs, as a renderer that samples them does.
    pub fn offer_dmabuf(&mut self, node: DrmNode, formats: Vec<Offered>) {
        self.record(&Record::Offer {
            device: node.device(),
            formats: formats.clone(),
        });
        self.server.offer_dmabuf(node, formats);
    }

    /// Has `importer` import clients' dmabufs from now on, ahead of the first
    /// picture that shows them.
    pub fn use_importer(&mut self, importer: Importer) {
        self.server.shared.importer = Some(importer);
    }

    /// Stands `fake` in for the kernel: for whether clients' buffers are
    /// ready, and for their synchronization timelines.
    pub fn use_fences(&mut self, fake: Fake) {
        self.server.shared.fences = Fences::Fake(fake.clone());
        self.use_timelines(Timelines::Fake(fake));
    }

    /// Clients may synchronize explicitly from now on.
    pub(crate) fn use_timelines(&mut self, timelines: Timelines) {
        self.record(&Record::Timelines);
        self.server.shared.timelines = Some(timelines);
    }

    /// Shows or hides the debug overlay; it changes only what is drawn.
    pub fn show_overlay(&mut self, show: bool) {
        self.desktop.show_overlay(show);
    }

    /// What programs were started with, where they are only kept.
    pub fn spawned(&self) -> &[Command] {
        self.spawner.kept()
    }

    pub fn wakeups(&self) -> &Wakeups {
        &self.wakeups
    }

    /// Takes a new client's socket. It is not trusted, whoever is behind it.
    pub fn connect(&mut self, socket: UnixStream) -> io::Result<ClientId> {
        self.connect_as(socket, Trust::Untrusted)
    }

    /// Takes the socket of a program xic started itself: no socket anyone
    /// else could have opened may come in here.
    pub fn connect_trusted(&mut self, socket: UnixStream) -> io::Result<ClientId> {
        self.connect_as(socket, Trust::Trusted)
    }

    pub(super) fn connect_as(&mut self, socket: UnixStream, trust: Trust) -> io::Result<ClientId> {
        let conn = Conn::new(socket, self.settings.outgoing_cap)?;
        let added = self.input(Input::Connected(Box::new(conn), trust));
        added.ok_or_else(|| io::Error::other("the client was not added"))
    }

    /// Opens the socket clients connect to in `directory`
    /// (`$XDG_RUNTIME_DIR`) and returns its name.
    pub fn listen(&mut self, directory: &Path) -> io::Result<&str> {
        let mut listener = Listener::bind(directory)?;
        listener.nested = matches!(self.backend, Backend::Nested(_));
        Ok(self.listener.insert(listener).name())
    }

    /// Tells a program we start where to connect.
    pub fn child_environment(&self, command: &mut Command) {
        if let Some(listener) = &self.listener {
            listener.child_environment(command);
        }
    }

    pub fn frame(&mut self) {
        self.input(Input::Frame);
    }

    /// Covers the screen until a locker takes it over and unlocks: for a
    /// session logged in without a password.
    pub fn cover(&mut self) {
        self.input(Input::Cover);
    }

    /// Reads a client's buffer, as whatever displays it would.
    pub fn read_buffer(&mut self, client: ClientId, buffer: u32, into: &mut Vec<u8>) -> bool {
        let read = self.server.read_buffer(client, buffer, into);
        self.arrange();
        read
    }

    pub fn set_shown(&mut self, client: ClientId, surface: u32, shown: bool) {
        self.input(Input::Shown {
            client,
            surface,
            shown,
        });
    }

    /// Moves a manual clock; a real one moves by itself.
    pub fn advance(&mut self, by: Duration) {
        let now = self.backend.advance(by);
        self.input(Input::Clock(now));
    }

    /// The single entry point. Returns the id of a client it added.
    pub fn input(&mut self, input: Input) -> Option<ClientId> {
        self.record_input(&input);
        if !arrange::moves_only(&input) {
            self.rest.disturb();
        }
        let mut added = None;
        match input {
            Input::Connected(conn, trust) => added = Some(self.add(*conn, trust)),
            Input::Bytes(id, bytes, fds) => self.server.feed(id, &bytes, fds),
            Input::Gone(id) => self.server.remove(id),
            Input::Proxy(id) => self.server.shared.proxy = Some(id),
            Input::Readable(id) => self.readable(id),
            Input::Writable(id) => {
                self.server.flush(id);
                self.latency.sent();
            }
            Input::Ready(id) => self.server.resume(id),
            Input::Clock(now) => {
                self.server.shared.now = now;
                self.desktop.set_time(now);
                self.refusing = None;
            }
            Input::Due => {
                self.desktop.timeout();
                self.server.check_pings();
                self.server.check_idle();
            }
            Input::Host => self.hear_host(),
            Input::Backend(event) => self.backend_event(desktop::OWN, event),
            Input::Monitor(number, event) => self.backend_event(number, event),
            Input::Plug(plug) => self.plug(&plug),
            Input::Unplug(number) => self.unplug(number),
            Input::Cover => self.server.cover(),
            Input::Rules => self.use_rules(crate::config::RULES),
            Input::Frame => {
                self.server.frame();
                self.desktop.handle(Event::Frame, self.server.shared.now);
                self.refusing = None;
            }
            Input::Keymap(keymap, size) => self.server.set_keymap(keymap, size),
            Input::HostSelection(board, types) => self.server.host_selection(board, types),
            Input::HostWants(board, kind, into) => self.server.host_wants(board, &kind, into),
            Input::HostDrag(said) => self.host_drag(said),
            Input::Entropy(bytes) => self.server.shared.tokens.add_entropy(bytes),
            Input::Set { key, value } => self.set(&key, &value),
            Input::RendererBlurs(can) => self.server.renderer_blurs(can),
            Input::Shown {
                client,
                surface,
                shown,
            } => self.server.set_shown(client, surface, shown),
        }
        self.arrange_again();
        self.record_answers();
        self.note_departures();
        if cfg!(debug_assertions) {
            self.server.check_invariants();
        }
        self.restock();
        added
    }

    /// Changes a setting. Only values that mean something get here, but for
    /// those of a recording made by another xic.
    fn set(&mut self, key: &str, value: &str) {
        match self.desktop.read_setting(key, value) {
            Ok(change) => self.desktop.change(change),
            Err(error) => crate::log!(Level::Warn, "{error}"),
        }
    }

    fn now(&self) -> Duration {
        self.backend.now()
    }

    /// How long a wait without a limit may take: `None`, for ever, unless
    /// something is due.
    pub fn sleep_limit(&self) -> Option<Duration> {
        self.until_due(&sources::SOURCES)
    }

    /// Runs until there is a monitor, or the window is gone: clients that
    /// find none give up, so they are let in only after this.
    pub fn wait_for_monitor(&mut self) -> io::Result<()> {
        while self.desktop.monitors().next().is_none() && !self.desktop.wants_to_quit() {
            self.turn(None)?;
        }
        self.outcome()
    }

    /// Runs until the window is closed, a signal asks us to end or the
    /// emergency exit is pressed; an error if there was no going on.
    pub fn run(&mut self) -> io::Result<()> {
        while !self.desktop.wants_to_quit() {
            self.turn(None)?;
        }
        self.outcome()
    }

    /// Writes out what is queued for clients, without waiting: a replay's
    /// stand-in for a turn.
    pub fn settle_output(&mut self) {
        self.flush_clients();
        self.arrange();
        self.note_departures();
    }

    /// Waits for something a source waits for, at most `timeout` (`None`: as
    /// long as it takes), gives each its turn and sends what that produced.
    /// Returns how many sockets were ready.
    pub fn turn(&mut self, timeout: Option<Duration>) -> io::Result<usize> {
        self.turn_with(&sources::SOURCES, timeout)
    }
}
