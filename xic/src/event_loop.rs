//! The one loop: it waits in `poll()` and turns what happened into inputs.
//! Every input to the server and the desktop enters through
//! `EventLoop::input`, so that recording and replay have a single place to
//! hook. Single-threaded, and with nothing to do it sleeps: it limits a wait
//! only while a held key is due to repeat.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use wire::conn::{Conn, Fill};

use crate::backend::headless::Headless;
use crate::backend::nested::{Nested, Presented};
use crate::backend::poll::PollSet;
use crate::backend::{Event, peer};
use crate::desktop::{self, Desktop};
use crate::log::Level;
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
}

/// Where the picture goes and time comes from.
enum Backend {
    Headless(Headless),
    Nested(Box<Nested>),
}

/// Where `XIC_RECORD` will write inputs down. It records nothing yet.
#[derive(Debug, Default)]
struct Recorder;

impl Recorder {
    fn input(&mut self, _input: &Input) {}

    /// The bytes behind a `Readable`, once read.
    fn received(&mut self, _client: ClientId, _bytes: &[u8]) {}
}

pub struct EventLoop {
    server: Server,
    backend: Backend,
    desktop: Desktop,
    /// Reused every turn.
    scene: Scene,
    heard: Vec<Event>,
    settings: Settings,
    recorder: Recorder,
    wakeups: Wakeups,
    /// Reused every turn: the sockets watched, and whose each one is.
    polled: PollSet,
    watched: Vec<ClientId>,
}

impl EventLoop {
    pub fn headless(settings: Settings) -> Self {
        let backend = Backend::Headless(Headless::default());
        Self::new(settings, backend, desktop::Options::default())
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
            settings,
            recorder: Recorder,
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
        self.recorder.input(&input);
        let mut added = None;
        match input {
            Input::Connected(conn, trust) => added = Some(self.server.add(*conn, trust)),
            Input::Readable(id) => self.readable(id),
            Input::Writable(id) => self.server.flush(id),
            Input::Clock(now) => {
                self.server.shared.now = now;
                self.desktop.set_time(now);
            }
            Input::Due => self.desktop.timeout(),
            Input::Host => self.hear_host(),
            Input::Backend(event) => self.desktop.handle(event, self.server.shared.now),
        }
        if cfg!(debug_assertions) {
            self.server.check_invariants();
        }
        added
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

    fn readable(&mut self, id: ClientId) {
        if self.server.read(id) != Some(Fill::Read) {
            return;
        }
        if let Some(client) = self.server.client(id) {
            self.recorder.received(id, client.conn.last_read());
        }
        self.server.dispatch(id);
    }

    /// Waits for something to happen, at most `timeout` (`None`: as long as
    /// it takes), handles it and sends what that produced. Returns how many
    /// sockets were ready.
    pub fn turn(&mut self, timeout: Option<Duration>) -> io::Result<usize> {
        // Anything queued outside a turn goes out before we sleep.
        self.server.flush_all();
        self.present()?;
        self.polled.clear();
        self.watched.clear();
        if let Backend::Nested(nested) = &self.backend {
            self.polled.watch(nested.as_fd(), nested.pending());
        }
        // Where the clients' entries start.
        let first = usize::from(matches!(self.backend, Backend::Nested(_)));
        for (id, client) in self.server.clients() {
            self.polled
                .watch(client.conn.as_fd(), client.conn.pending() > 0);
            self.watched.push(id);
        }
        let limit = [timeout, self.sleep_limit()].into_iter().flatten().min();
        let ready = self.polled.wait(limit)?;
        let now = self.now();
        let due = self.desktop.deadline().is_some_and(|due| due <= now);
        if ready > 0 || due {
            self.wakeups.record();
            self.input(Input::Clock(now));
        }
        if first == 1 && self.polled.readable(0) {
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
        self.server.flush_all();
        self.present()?;
        Ok(ready)
    }
}
