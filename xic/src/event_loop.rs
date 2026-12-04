//! The one loop: it waits in `poll()` and turns what happened into inputs.
//! Every input to the server enters through `EventLoop::input`, so that
//! recording and replay have a single place to hook. Single-threaded, and it
//! sets no timers of its own: with nothing to do it sleeps.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::time::Duration;

use wire::conn::{Conn, Fill};

use crate::backend::headless::Headless;
use crate::backend::peer;
use crate::backend::poll::PollSet;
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
    backend: Headless,
    settings: Settings,
    recorder: Recorder,
    wakeups: Wakeups,
    /// Reused every turn: the sockets watched, and whose each one is.
    polled: PollSet,
    watched: Vec<ClientId>,
}

impl EventLoop {
    pub fn headless(settings: Settings) -> Self {
        EventLoop {
            server: Server::new(settings.globals),
            backend: Headless::default(),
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

    /// Moves the headless clock.
    pub fn advance(&mut self, by: Duration) {
        let now = self.backend.advance(by);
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
            Input::Clock(now) => self.server.shared.now = now,
        }
        if cfg!(debug_assertions) {
            self.server.check_invariants();
        }
        added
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
        self.polled.clear();
        self.watched.clear();
        for (id, client) in self.server.clients() {
            self.polled
                .watch(client.conn.as_fd(), client.conn.pending() > 0);
            self.watched.push(id);
        }
        let ready = self.polled.wait(timeout)?;
        if ready > 0 {
            self.wakeups.record();
        }
        for index in 0..self.watched.len() {
            let id = self.watched[index];
            if self.polled.writable(index) {
                self.input(Input::Writable(id));
            }
            if self.polled.readable(index) {
                self.input(Input::Readable(id));
            }
        }
        self.server.flush_all();
        Ok(ready)
    }
}
