//! Keeping X11 programs served: `xwayland-satellite` runs beside xic as an
//! ordinary client, is started again when it ends, less and less often while
//! it keeps ending at once or cannot be run, and is given up after too many
//! such tries; one not installed is given up at once. The display is held
//! across them, so what programs were told stays true.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use super::restart::Restart;
use super::sources::Source;
use super::{EventLoop, Input};
use crate::backend::control::peer;
use crate::backend::satellite::Satellite;
use crate::backend::x_display::XDisplay;
use crate::config;
use crate::log::Level;
use crate::server::ClientId;

#[derive(Default)]
pub(super) struct Xwayland {
    /// What to run, and where X keeps its locks; `None` until asked for.
    wanted: Option<(String, PathBuf)>,
    running: Option<Satellite>,
    /// The display held for it: from its first start until it is given up.
    held: Option<XDisplay>,
    restart: Restart,
}

impl Xwayland {
    /// The display programs reach X on, while one is held.
    pub(super) fn display(&self) -> Option<u32> {
        self.held.as_ref().map(|d| d.number)
    }
}

impl EventLoop {
    /// Serves X11 programs from now on with `program`, on a display free
    /// under `root`. Call once xic listens: it connects as a client.
    pub fn serve_x11(&mut self, program: &str, root: PathBuf) {
        self.xwayland.wanted = Some((program.to_owned(), root));
        self.start_satellite();
    }

    /// The display programs reach X on, while one is held.
    pub fn x_display(&self) -> Option<u32> {
        self.xwayland.display()
    }

    /// Takes the socket of a client that connected by xic's name: the
    /// satellite's, which every X11 program is behind, is known by its
    /// process being the one we run.
    pub(super) fn take_client(&mut self, socket: UnixStream) -> io::Result<()> {
        let running = self.xwayland.running.as_ref().map(Satellite::process);
        let process = peer::process(socket.as_fd()).ok();
        let satellite = running.is_some() && process == running;
        let client = self.connect(socket)?;
        if satellite {
            crate::log!(Level::Info, "X11's satellite has connected");
            self.stands_for_many(client);
        } else if self.desktop.returning().is_some()
            && let Some(process) = process
            && let Some(start) = peer::number_given(process, config::REOPENED_VARIABLE)
        {
            self.input(Input::Started(client, start));
        }
        Ok(())
    }

    /// Says `client` stands for many programs: it gets more of what is
    /// shared out among clients, and its new windows wait a moment.
    pub fn stands_for_many(&mut self, client: ClientId) {
        self.input(Input::Proxy(client));
    }

    fn start_satellite(&mut self) {
        let now = self.now();
        let x = &mut self.xwayland;
        x.restart.started(now);
        let (Some((program, root)), Some(listener)) = (&x.wanted, &self.listener) else {
            return;
        };
        if x.held.is_none() {
            x.held = XDisplay::claim(root)
                .inspect(|d| {
                    let n = d.number;
                    crate::log!(Level::Info, "X11 programs can connect with DISPLAY=:{n}");
                })
                .inspect_err(|error| crate::log!(Level::Warn, "no X display: {error}"))
                .ok();
        }
        let Some(display) = &x.held else {
            return self.plan_restart(now);
        };
        let environment = |c: &mut _| listener.child_environment(c);
        match Satellite::start(program, display, environment) {
            Ok(running) => {
                let n = display.number;
                crate::log!(Level::Info, "{program} started for DISPLAY=:{n}");
                x.running = Some(running);
            }
            // Not installed: trying again would only keep X programs waiting.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                x.held = None;
                crate::log!(Level::Error, "X11 is not served, no {program}: {error}");
            }
            // The display stays held: programs were told of it.
            Err(error) => {
                crate::log!(Level::Warn, "{program} could not be started: {error}");
                self.plan_restart(now);
            }
        }
    }

    fn plan_restart(&mut self, now: Duration) {
        if self.xwayland.restart.ended(now).is_none() {
            // Those who wait for it are turned away.
            self.xwayland.held = None;
            crate::log!(Level::Error, "X11 is given up: it kept ending at once");
        }
    }

    fn satellite_turn(&mut self, ended: bool) {
        if !ended {
            return self.start_satellite();
        }
        if let Some(running) = self.xwayland.running.take() {
            let how = running.reap();
            crate::log!(
                Level::Warn,
                "X11 ended: {how}; the system log (journalctl) says why"
            );
            let now = self.now();
            self.plan_restart(now);
        }
    }
}

/// Watched while it runs; due when it is to be started again.
pub(super) const XWAYLAND: Source = Source {
    inputs_only: false,
    closes: true,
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
