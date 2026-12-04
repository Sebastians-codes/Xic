//! The one loop: it waits in `poll()` and turns what happened into inputs.
//! Every input to the server and the desktop enters through
//! `EventLoop::input`, so that recording and replay have a single place to
//! hook. Single-threaded, and with nothing to do it sleeps: it limits a wait
//! only while a held key is due to repeat.

mod arrange;
mod host;
mod recording;
mod seat;

use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use layout::{Point, Size};
use wire::conn::{Conn, Fill};

use crate::backend::drm_node::DrmNode;
use crate::backend::headless::Headless;
use crate::backend::listener::Listener;
use crate::backend::nested::{FromHost, Nested, Presented};
use crate::backend::poll::PollSet;
use crate::backend::random::Random;
use crate::backend::spawn::Spawner;
use crate::backend::{Event, cpu_time, peer};
use crate::desktop::{self, Desktop};
use crate::input::bindings::Spawn;
use crate::log::Level;
use crate::record::Recorder;
use crate::render::scene::Scene;
use crate::server::{Board, ClientId, Order, Server, Settings, Trust, Wish, registry};
use crate::surface::dmabuf::Offered;
use crate::wakeups::Wakeups;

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
    /// A backend reports input or a change of its monitor.
    Backend(Event),
    /// A frame was shown.
    Frame,
    /// The backend has a keymap, of this size, for our clients.
    Keymap(OwnedFd, u32),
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
    /// Randomness for an activation token.
    Entropy([u8; 16]),
    /// A replayed client sent this.
    Bytes(ClientId, Vec<u8>, Vec<OwnedFd>),
    /// A replayed client's connection ended.
    Gone(ClientId),
}

/// Where the picture goes and time comes from.
enum Backend {
    Headless(Headless),
    Nested(Box<Nested>),
}

pub struct EventLoop {
    server: Server,
    backend: Backend,
    desktop: Desktop,
    /// Reused every turn.
    scene: Scene,
    heard: Vec<Event>,
    /// Where tokens' randomness comes from; a replay brings its own.
    random: Option<Random>,
    from_host: Vec<FromHost>,
    /// Reused for passing a client's cursor on.
    cursor_pixels: Vec<u32>,
    /// Reused while passing wishes and orders between server and desktop.
    wishes: Vec<Wish>,
    orders: Vec<Order>,
    spawns: Vec<Spawn>,
    spawner: Spawner,
    /// The monitor size the clients were last told.
    told_size: Size,
    listener: Option<Listener>,
    /// Set while accepting fails, to the number of clients there were: the
    /// socket is not watched until something may have changed.
    refusing: Option<usize>,
    settings: Settings,
    /// `None` unless recording, which then costs a branch.
    recorder: Option<Recorder>,
    wakeups: Wakeups,
    /// Reused every turn: the sockets watched, and whose each one is.
    polled: PollSet,
    watched: Vec<ClientId>,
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
        Ok(())
    }

    /// Runs in a window of the compositor behind `nested`.
    pub fn nested(settings: Settings, nested: Nested, options: desktop::Options) -> Self {
        Self::new(settings, Backend::Nested(Box::new(nested)), options)
    }

    fn new(settings: Settings, backend: Backend, options: desktop::Options) -> Self {
        let spawner = match backend {
            Backend::Headless(_) => Spawner::Keep(Vec::new()),
            Backend::Nested(_) => Spawner::Run,
        };
        EventLoop {
            spawns: Vec::new(),
            spawner,
            server: Server::new(settings.globals),
            backend,
            desktop: Desktop::new(options),
            scene: Scene::default(),
            heard: Vec::new(),
            random: None,
            from_host: Vec::new(),
            cursor_pixels: Vec::new(),
            wishes: Vec::new(),
            orders: Vec::new(),
            told_size: Size::default(),
            listener: None,
            refusing: None,
            settings,
            recorder: None,
            wakeups: Wakeups::default(),
            polled: PollSet::default(),
            watched: Vec::new(),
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
        self.server.offer_dmabuf(node, formats);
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

    /// Takes a new client's socket.
    pub fn connect(&mut self, socket: UnixStream) -> io::Result<ClientId> {
        let conn = Conn::new(socket, self.settings.outgoing_cap)?;
        let executable = peer::executable(&conn);
        let trust = registry::trust_of(executable.as_deref(), &self.settings.trusted);
        let added = self.input(Input::Connected(Box::new(conn), trust));
        added.ok_or_else(|| io::Error::other("the client was not added"))
    }

    /// Opens the socket clients connect to in `directory`
    /// (`$XDG_RUNTIME_DIR`) and returns its name.
    pub fn listen(&mut self, directory: &Path) -> io::Result<&str> {
        Ok(self.listener.insert(Listener::bind(directory)?).name())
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

    /// Takes every client waiting at the socket.
    fn accept(&mut self) {
        loop {
            match self.listener.as_ref().map(Listener::accept) {
                Some(Ok(Some(socket))) => {
                    if let Err(error) = self.connect(socket) {
                        crate::log!(Level::Warn, "a client could not be taken: {error}");
                    }
                }
                Some(Err(error)) => {
                    crate::log!(Level::Warn, "cannot accept clients: {error}");
                    self.refusing = Some(self.server.clients().count());
                    return;
                }
                _ => return,
            }
        }
    }

    /// Moves a manual clock; a real one moves by itself.
    pub fn advance(&mut self, by: Duration) {
        let now = match &mut self.backend {
            Backend::Headless(backend) => backend.advance(by),
            Backend::Nested(nested) => {
                nested.clock.advance(by);
                nested.clock.now()
            }
        };
        self.input(Input::Clock(now));
    }

    /// The single entry point. Returns the id of a client it added.
    pub fn input(&mut self, input: Input) -> Option<ClientId> {
        self.record_input(&input);
        let mut added = None;
        match input {
            Input::Connected(conn, trust) => added = Some(self.add(*conn, trust)),
            Input::Bytes(id, bytes, fds) => self.server.feed(id, &bytes, fds),
            Input::Gone(id) => self.server.remove(id),
            Input::Readable(id) => self.readable(id),
            Input::Writable(id) => self.server.flush(id),
            Input::Clock(now) => {
                self.server.shared.now = now;
                self.desktop.set_time(now);
                self.refusing = None;
            }
            Input::Due => {
                self.desktop.timeout();
                self.server.check_pings();
            }
            Input::Host => self.hear_host(),
            Input::Backend(event) => {
                if event == Event::Frame {
                    self.server.frame();
                }
                if let Event::Pointer { x, y } = event {
                    let popup = self.popup_at(Point { x, y }).is_some();
                    self.desktop.set_on_popup(popup);
                }
                self.desktop.handle(event, self.server.shared.now);
            }
            Input::Frame => {
                self.server.frame();
                self.desktop.handle(Event::Frame, self.server.shared.now);
                self.refusing = None;
            }
            Input::Keymap(keymap, size) => self.server.set_keymap(keymap, size),
            Input::HostSelection(board, types) => self.server.host_selection(board, types),
            Input::HostWants(board, kind, into) => self.server.host_wants(board, &kind, into),
            Input::Entropy(bytes) => self.server.shared.tokens.add_entropy(bytes),
            Input::Shown {
                client,
                surface,
                shown,
            } => self.server.set_shown(client, surface, shown),
        }
        self.arrange();
        self.note_departures();
        if cfg!(debug_assertions) {
            self.server.check_invariants();
        }
        self.restock();
        added
    }

    fn now(&self) -> Duration {
        match &self.backend {
            Backend::Headless(backend) => backend.now(),
            Backend::Nested(nested) => nested.clock.now(),
        }
    }

    /// When something is due without any event: a repeating key, or a ping
    /// waiting too long for its answer.
    fn deadline(&self) -> Option<Duration> {
        let due = [self.desktop.deadline(), self.server.ping_deadline()];
        due.into_iter().flatten().min()
    }

    /// How long a wait without a limit may take: `None`, for ever, unless
    /// something is due.
    pub fn sleep_limit(&self) -> Option<Duration> {
        Some(self.deadline()?.saturating_sub(self.now()))
    }

    /// Shows the desktop if it changed and the backend can take a frame.
    fn present(&mut self) -> io::Result<()> {
        let Backend::Nested(nested) = &mut self.backend else {
            return Ok(());
        };
        let waiting = self.server.wants_frames();
        let new = self.desktop.dirty() || self.server.shared.changed;
        if (new || waiting) && nested.ready() {
            // The clock is only read for the overlay.
            let started = self.desktop.overlay_shown().then(cpu_time::thread);
            let server = &self.server;
            self.desktop
                .compose(&mut self.scene, |window, rect, popups, out| {
                    server.compose(window, rect, popups, out);
                });
            let again = self.desktop.animating() || waiting;
            let mut pixels = self.server.pixels();
            let presented = nested.present(&self.scene, again, &mut pixels)?;
            pixels.finish();
            self.server.shared.changed = false;
            if let Some(started) = started {
                let cost = cpu_time::thread().saturating_sub(started);
                self.desktop.frame_cost(cost);
            }
            if presented == Presented::Later {
                self.desktop.redraw();
            }
        }
        nested.flush()
    }

    /// Runs until there is a monitor, or the window is gone: clients that
    /// find none give up, so they are let in only after this.
    pub fn wait_for_monitor(&mut self) -> io::Result<()> {
        while self.desktop.output().is_none() && !self.desktop.wants_to_quit() {
            self.turn(None)?;
        }
        Ok(())
    }

    /// Runs until the window is closed or the emergency exit is pressed.
    pub fn run(&mut self) -> io::Result<()> {
        while !self.desktop.wants_to_quit() {
            self.turn(None)?;
        }
        Ok(())
    }

    /// Writes out what is queued for clients, without waiting: a replay's
    /// stand-in for a turn.
    pub fn settle_output(&mut self) {
        self.server.flush_all();
        self.arrange();
        self.note_departures();
    }

    fn readable(&mut self, id: ClientId) {
        if self.server.read(id) != Some(Fill::Read) {
            return;
        }
        if let Some(recorder) = &mut self.recorder
            && let Some(client) = self.server.client(id)
            && let Err(error) = recorder.received(client.number, &client.conn)
        {
            crate::log!(Level::Error, "recording stopped: {error}");
            self.recorder = None;
        }
        self.server.dispatch(id);
    }

    /// Fills the poll set: the listening socket, if watched, the nested
    /// backend's host, if any, then the clients. Returns whether the
    /// listening socket is in it.
    fn watch_sockets(&mut self) -> bool {
        let clients = self.server.clients().count();
        // A client that left freed a descriptor.
        self.refusing = self.refusing.filter(|&before| clients >= before);
        self.polled.clear();
        self.watched.clear();
        let listener = self.listener.as_ref().filter(|_| self.refusing.is_none());
        if let Some(listener) = listener {
            self.polled.watch(listener.as_fd(), false);
        }
        if let Backend::Nested(nested) = &self.backend {
            self.polled.watch(nested.as_fd(), nested.pending());
        }
        for (id, client) in self.server.clients() {
            self.polled
                .watch(client.conn.as_fd(), client.conn.pending() > 0);
            self.watched.push(id);
        }
        listener.is_some()
    }

    /// Waits for something to happen, at most `timeout` (`None`: as long as
    /// it takes), handles it and sends what that produced. Returns how many
    /// sockets were ready.
    pub fn turn(&mut self, timeout: Option<Duration>) -> io::Result<usize> {
        // Anything queued outside a turn goes out before we sleep.
        self.server.flush_all();
        self.present()?;
        let listening = self.watch_sockets();
        // Where the clients' entries start.
        let host = usize::from(listening);
        let nested = matches!(self.backend, Backend::Nested(_));
        let first = host + usize::from(nested);
        let limit = [timeout, self.sleep_limit()].into_iter().flatten().min();
        let ready = self.polled.wait(limit)?;
        let now = self.now();
        let due = self.deadline().is_some_and(|due| due <= now);
        if ready > 0 || due {
            self.wakeups.record();
            self.input(Input::Clock(now));
        }
        if nested && self.polled.readable(host) {
            self.input(Input::Host);
        }
        for index in 0..self.watched.len() {
            let id = self.watched[index];
            if self.polled.writable(first + index) {
                self.input(Input::Writable(id));
            }
            if self.polled.readable(first + index) {
                self.input(Input::Readable(id));
            }
        }
        // After what arrived: a key released just now repeats no more.
        if self.deadline().is_some_and(|due| due <= now) {
            self.input(Input::Due);
        }
        if listening && self.polled.readable(0) {
            self.accept();
        }
        self.server.flush_all();
        // A client lost while writing takes its windows along.
        self.arrange();
        self.note_departures();
        self.present()?;
        Ok(ready)
    }
}
