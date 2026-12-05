//! Keeping X11 programs served: `xwayland-satellite` runs beside xic as an
//! ordinary client, is started again when it ends, less and less often while
//! it keeps ending at once, and is given up after too many such ends.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use super::EventLoop;
use super::restart::Restart;
use super::sources::Source;
use crate::backend::control::peer;
use crate::backend::satellite::{self, Satellite};
use crate::log::Level;
use crate::server::ClientId;

#[derive(Default)]
pub(super) struct Xwayland {
    /// What to run, and where X keeps its locks; `None` until asked for.
    wanted: Option<(String, PathBuf)>,
    running: Option<Satellite>,
    restart: Restart,
}

impl Xwayland {
    /// The display programs reach X on, while something serves it.
    pub(super) fn display(&self) -> Option<u32> {
        self.running.as_ref().map(|s| s.display)
    }
}

impl EventLoop {
    /// Serves X11 programs from now on with `program`, on a display free
    /// under `root`. Call once xic listens: it connects as a client.
    pub fn serve_x11(&mut self, program: &str, root: PathBuf) {
        self.xwayland.wanted = Some((program.to_owned(), root));
        self.start_satellite();
    }

    /// The display programs reach X on, while something serves it.
    pub fn x_display(&self) -> Option<u32> {
        self.xwayland.display()
    }

    /// Takes the socket of a client that connected by xic's name: the
    /// satellite's, which every X11 program is behind, is known by its
    /// process being the one we run.
    pub(super) fn take_client(&mut self, socket: UnixStream) -> io::Result<()> {
        let running = self.xwayland.running.as_ref().map(Satellite::process);
        let peer = || peer::process(socket.as_fd()).ok();
        let satellite = running.is_some() && peer() == running;
        let client = self.connect(socket)?;
        if satellite {
            crate::log!(Level::Info, "X11's satellite has connected");
            self.stands_for_many(client);
        }
        Ok(())
    }

    /// Says `client` stands for many programs, and gets more of what is
    /// shared out among clients.
    pub fn stands_for_many(&mut self, client: ClientId) {
        self.server.proxy = Some(client);
    }

    fn start_satellite(&mut self) {
        let now = self.now();
        self.xwayland.restart.started(now);
        let (Some((program, root)), Some(listener)) = (&self.xwayland.wanted, &self.listener)
        else {
            return;
        };
        let started = satellite::free_display(root)
            .ok_or_else(|| std::io::Error::other("every X display is taken"))
            .and_then(|display| {
                Satellite::start(program, display, |c| listener.child_environment(c))
            });
        match started {
            Ok(running) => {
                let display = running.display;
                crate::log!(
                    Level::Info,
                    "X11 programs can connect with DISPLAY=:{display}"
                );
                self.xwayland.running = Some(running);
            }
            Err(error) => {
                crate::log!(Level::Warn, "{program} could not be started: {error}");
                self.plan_restart(now);
            }
        }
    }

    fn plan_restart(&mut self, now: Duration) {
        if self.xwayland.restart.ended(now).is_none() {
            crate::log!(Level::Error, "X11 is given up: it kept ending at once");
        }
    }

    fn satellite_turn(&mut self, ended: bool) {
        if !ended {
            return self.start_satellite();
        }
        if let Some(running) = self.xwayland.running.take() {
            crate::log!(Level::Warn, "X11 ended: {}", running.reap());
            let now = self.now();
            self.plan_restart(now);
        }
    }
}

/// Watched while it runs; due when it is to be started again.
pub(super) const XWAYLAND: Source = Source {
    watch: |event_loop| {
        if let Some(running) = &event_loop.xwayland.running {
            event_loop.polled.watch(running.as_fd(), false);
        }
    },
    due: |event_loop| event_loop.xwayland.restart.next,
    ready: |event_loop, entries| {
        let ended = entries.clone().any(|at| event_loop.polled.readable(at));
        event_loop.satellite_turn(ended);
    },
};
