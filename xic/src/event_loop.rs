//! The one loop: it waits in `poll()` and turns what happened into inputs.
//! Every input to the server and the desktop enters through
//! `EventLoop::input`, so that recording and replay have a single place to
//! hook. Single-threaded, and with nothing to do it sleeps: it limits a wait
//! only while a held key is due to repeat.

use std::fmt::Write;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use wire::conn::{Conn, Fill};

use crate::backend::headless::Headless;
use crate::backend::listener::Listener;
use crate::backend::nested::{Nested, Presented};
use crate::backend::poll::PollSet;
use crate::backend::{Event, peer};
use crate::desktop::{self, Desktop};
use crate::log::Level;
use crate::record::{Record, Recorder};
use crate::render::scene::Scene;
use crate::server::{ClientId, Server, Settings, Trust, registry};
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
    /// A client's surface came into sight or left it.
    Shown {
        client: ClientId,
        surface: u32,
        shown: bool,
    },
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
        EventLoop {
            server: Server::new(settings.globals),
            backend,
            desktop: Desktop::new(options),
            scene: Scene::default(),
            heard: Vec::new(),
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
            Input::Due => self.desktop.timeout(),
            Input::Host => self.hear_host(),
            Input::Backend(event) => self.desktop.handle(event, self.server.shared.now),
            Input::Frame => {
                self.server.frame();
                self.refusing = None;
            }
            Input::Shown {
                client,
                surface,
                shown,
            } => self.server.set_shown(client, surface, shown),
        }
        self.note_departures();
        if cfg!(debug_assertions) {
            self.server.check_invariants();
        }
        added
    }

    fn record(&mut self, record: &Record<'_>) {
        let Some(recorder) = &mut self.recorder else {
            return;
        };
        if let Err(error) = recorder.write(record) {
            crate::log!(Level::Error, "recording stopped: {error}");
            self.recorder = None;
        }
    }

    /// Records the inputs that are complete as they arrive. Sockets are
    /// recorded by what is read from them, and the host by the events it
    /// turns into.
    fn record_input(&mut self, input: &Input) {
        if self.recorder.is_none() {
            return;
        }
        match *input {
            Input::Clock(now) => self.record(&Record::Clock(now)),
            Input::Due => self.record(&Record::Due),
            Input::Backend(event) => self.record(&Record::Event(event)),
            Input::Frame => self.record(&Record::Frame),
            Input::Shown {
                client,
                surface,
                shown,
            } => {
                // For a client already gone it changes nothing.
                if let Some(client) = self.server.client(client) {
                    let number = client.number;
                    self.record(&Record::Shown {
                        number,
                        surface,
                        shown,
                    });
                }
            }
            _ => {}
        }
    }

    fn add(&mut self, conn: Conn, trust: Trust) -> ClientId {
        let id = self.server.add(conn, trust);
        if let Some(client) = self.server.client(id) {
            let number = client.number;
            self.record(&Record::Connect { number, trust });
        }
        id
    }

    fn note_departures(&mut self) {
        if self.recorder.is_none() {
            self.server.departed().for_each(drop);
            return;
        }
        let gone: Vec<u64> = self.server.departed().collect();
        for number in gone {
            self.record(&Record::Gone { number });
        }
    }

    /// The state as text (`xic dump`): the layout, then every client's
    /// objects.
    pub fn dump(&self) -> String {
        let mut text = self.desktop.layout().dump();
        for (_, client) in self.server.clients() {
            // Writing to a String cannot fail.
            let _ = write!(text, "client {} {:?}:", client.number, client.trust);
            for (id, object) in client.objects.iter() {
                let _ = write!(text, " {}@{id}v{}", object.iface.name(), object.version);
            }
            text.push('\n');
        }
        text
    }

    /// Reads the host and feeds what it said back in as inputs.
    fn hear_host(&mut self) {
        let Backend::Nested(nested) = &mut self.backend else {
            return;
        };
        let mut heard = std::mem::take(&mut self.heard);
        if let Err(error) = nested.read(&mut heard) {
            crate::log!(Level::Error, "{error}");
            heard.push(Event::Closed);
        }
        for event in heard.drain(..) {
            self.input(Input::Backend(event));
        }
        self.heard = heard;
    }

    fn now(&self) -> Duration {
        match &self.backend {
            Backend::Headless(backend) => backend.now(),
            Backend::Nested(nested) => nested.clock.now(),
        }
    }

    /// How long a wait without a limit may take: `None`, for ever, unless
    /// something is due, which only a held key makes so.
    pub fn sleep_limit(&self) -> Option<Duration> {
        let due = self.desktop.deadline()?;
        Some(due.saturating_sub(self.now()))
    }

    /// Shows the desktop if it changed and the backend can take a frame.
    fn present(&mut self) -> io::Result<()> {
        let Backend::Nested(nested) = &mut self.backend else {
            return Ok(());
        };
        if self.desktop.dirty() && nested.ready() {
            self.desktop.compose(&mut self.scene);
            if nested.present(&self.scene, self.desktop.animating())? == Presented::Later {
                self.desktop.redraw();
            }
        }
        nested.flush()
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
        let due = self.desktop.deadline().is_some_and(|due| due <= now);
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
        if self.desktop.deadline().is_some_and(|due| due <= now) {
            self.input(Input::Due);
        }
        if listening && self.polled.readable(0) {
            self.accept();
        }
        self.server.flush_all();
        self.note_departures();
        self.present()?;
        Ok(ready)
    }
}
