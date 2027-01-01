//! The privileged programs xic runs: each on a socket of its own and
//! watched, and started again as its [`Keep`] says.

use std::io;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::EventLoop;
use super::restart::Restart;
use super::sources::Source;
use crate::backend::child::Child;
use crate::backend::helper;
use crate::backend::trusted;
use crate::config::{self, Keep, Privileged, Way};
use crate::log::Level;
use crate::server::ClientId;

struct Program {
    of: &'static Privileged,
    running: Option<Child>,
    /// The connection on the socket made for the one running.
    client: Option<ClientId>,
    restart: Restart,
}

#[derive(Default)]
pub(super) struct Programs {
    list: Vec<Program>,
    /// Reused every turn: whose each watched descriptor is.
    watched: Vec<usize>,
}

impl Programs {
    /// Whether `process` is one that runs with the portal's socket.
    pub fn listens(&self, process: u32) -> bool {
        let listening = self.list.iter().filter(|p| p.of.way == Way::Listening);
        let mut running = listening.filter_map(|p| p.running.as_ref());
        running.any(|child| child.id() == process)
    }
}

impl EventLoop {
    /// What starts with the session, once xic listens: X11 first, so that
    /// the programs are told where it is.
    pub fn start_session(&mut self, programs: &'static [Privileged], x11: Option<(&str, PathBuf)>) {
        if let Some((satellite, root)) = x11 {
            self.serve_x11(satellite, root);
        }
        for program in programs.iter().filter(|p| p.enabled) {
            self.run_privileged(program);
        }
    }

    /// Runs the session's `script` with `ready`, once, where clients and X11
    /// are served: it learns from its environment where.
    pub fn announce_ready(&mut self, script: &str) {
        let Some(listener) = &self.listener else {
            crate::log!(Level::Warn, "{script}: no socket to tell of");
            return;
        };
        let x11 = self.xwayland.display();
        let argv = ["sh", script, "ready"];
        let started = self.spawner.start(&argv, |command| {
            listener.child_environment(command);
            // The ready script alone needs these.
            for name in config::SESSION_VARIABLES {
                if let Some(value) = std::env::var_os(name) {
                    command.env(name, value);
                }
            }
            command.env_remove("DISPLAY").envs(config::ENVIRONMENT);
            if let Some(display) = x11 {
                command.env("DISPLAY", format!(":{display}"));
            }
        });
        match started {
            Ok(Some(shell)) => self.leave("the session's shell", shell),
            Ok(None) => {}
            Err(error) => crate::log!(Level::Warn, "{script} could not be run: {error}"),
        }
    }

    /// Runs a privileged program, unless it runs already.
    pub fn run_privileged(&mut self, of: &'static Privileged) {
        let list = &mut self.programs.list;
        let at = match list.iter().position(|p| p.of.name == of.name) {
            Some(at) => at,
            None => {
                list.push(Program {
                    of,
                    running: None,
                    client: None,
                    restart: Restart::default(),
                });
                list.len() - 1
            }
        };
        // A locker nobody can hear from any more is as good as dead.
        if self.deaf(at) {
            self.dismiss(at);
        }
        let program = &mut self.programs.list[at];
        if program.running.is_none() {
            // Asked for anew: the waits start over.
            program.restart = Restart::default();
            self.start_program(at);
        }
    }

    /// The names of the privileged programs running.
    pub fn privileged_running(&self) -> impl Iterator<Item = &'static str> {
        let running = self.programs.list.iter().filter(|p| p.running.is_some());
        running.map(|p| p.of.name)
    }

    fn start_program(&mut self, at: usize) {
        let now = self.now();
        let Some(program) = self.programs.list.get_mut(at) else {
            return;
        };
        program.restart.started(now);
        let of = program.of;
        let connected = match of.way {
            Way::Handed => self.start_handed(of),
            Way::Listening => self.start_listening(of).map(|child| (child, None)),
        };
        match connected {
            Ok((child, client)) => {
                let program = &mut self.programs.list[at];
                (program.running, program.client) = (Some(child), client);
            }
            Err(error) => {
                crate::log!(Level::Warn, "{} could not be started: {error}", of.name);
                if self.again(of.keep) {
                    self.programs.list[at].restart.ended(now);
                }
            }
        }
    }

    /// What a privileged program finds around it.
    pub(super) fn surroundings(&self) -> impl Fn(&mut Command) {
        let (listener, x11) = (self.listener.as_ref(), self.xwayland.display());
        move |command| {
            // What it starts finds xic by name, and so isn't trusted: only
            // its own socket is.
            command
                .env_remove("DISPLAY")
                .env_remove("WAYLAND_DISPLAY")
                .envs(config::ENVIRONMENT);
            if let Some(listener) = listener {
                listener.child_environment(command);
            }
            if let Some(display) = x11 {
                command.env("DISPLAY", format!(":{display}"));
            }
        }
    }

    /// Runs `of` on a connection made for it.
    fn start_handed(&mut self, of: &Privileged) -> io::Result<(Child, Option<ClientId>)> {
        let (child, socket) = trusted::start(of.argv, self.surroundings())?;
        match self.connect_trusted(socket) {
            Ok(client) => Ok((child, Some(client))),
            Err(error) => {
                // Without a connection it is of no use.
                self.end(of.name, child);
                Err(error)
            }
        }
    }

    /// Runs `of` with the portal's socket as its display.
    fn start_listening(&mut self, of: &Privileged) -> io::Result<Child> {
        let path = self.portal_socket()?.to_owned();
        let [program, arguments @ ..] = of.argv else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let mut command = helper::command(program, arguments);
        command.stdin(Stdio::null());
        self.surroundings()(&mut command);
        command.env("WAYLAND_DISPLAY", path);
        Child::spawn(command)
    }

    /// Whether program `at` is a locker that runs without its connection.
    fn deaf(&self, at: usize) -> bool {
        let program = &self.programs.list[at];
        let lost = program
            .client
            .is_some_and(|c| self.server.client(c).is_none());
        program.of.keep == Keep::WhileLocked && program.running.is_some() && lost
    }

    /// Kills program `at`, if it runs, and leaves it to be collected.
    fn dismiss(&mut self, at: usize) {
        let program = &mut self.programs.list[at];
        let name = program.of.name;
        if let Some(child) = program.running.take() {
            self.end(name, child);
        }
    }

    /// With the screen locked, ends the lockers that can no longer unlock it;
    /// they are then started again like any that died.
    pub(super) fn end_deaf_lockers(&mut self) {
        if !self.server.locked() {
            return;
        }
        for at in 0..self.programs.list.len() {
            if !self.deaf(at) {
                continue;
            }
            let of = self.programs.list[at].of;
            crate::log!(
                Level::Warn,
                "{} is no longer connected and cannot unlock",
                of.name
            );
            self.dismiss(at);
            if self.again(of.keep) {
                self.start_later(at);
            }
        }
    }

    /// Plans another start of program `at`, or gives it up.
    fn start_later(&mut self, at: usize) {
        let now = self.now();
        let program = &mut self.programs.list[at];
        if program.restart.ended(now).is_none() {
            let name = program.of.name;
            crate::log!(Level::Error, "{name} is given up: it kept ending at once");
        }
    }

    /// Whether a program kept like this is to run again as things are.
    fn again(&self, keep: Keep) -> bool {
        match keep {
            Keep::Running => true,
            Keep::Once => false,
            Keep::WhileLocked => self.server.locked() && self.server.shared.lock.holder().is_none(),
        }
    }

    /// Program `at` has ended.
    fn program_ended(&mut self, at: usize) {
        let Some(program) = self.programs.list.get_mut(at) else {
            return;
        };
        // Word of an end may be about the one this replaced since the poll.
        let Some(child) = program.running.take_if(|child| child.has_ended()) else {
            return;
        };
        let of = program.of;
        let ended = child.reap();
        let well = ended.as_ref().is_ok_and(|s| s.success());
        let again = self.again(of.keep);
        if well && !again {
            return;
        }
        let how = ended.map_or_else(|e| e.to_string(), |s| s.to_string());
        crate::log!(Level::Warn, "{} ended: {how}", of.name);
        if again {
            self.start_later(at);
        }
    }

    /// A new start of program `at` is due.
    fn start_due(&mut self, at: usize) {
        // Meanwhile the screen may have been unlocked, or taken over.
        match self.again(self.programs.list[at].of.keep) {
            true => self.start_program(at),
            false => self.programs.list[at].restart.next = None,
        }
    }
}

/// Each running program's end, and the next new start that is due.
pub(super) const PROGRAMS: Source = Source {
    inputs_only: false,
    closes: true,
    watch: |event_loop| {
        let programs = &mut event_loop.programs;
        programs.watched.clear();
        for (at, program) in programs.list.iter().enumerate() {
            if let Some(child) = &program.running {
                event_loop.polled.watch(child.as_fd(), false);
                programs.watched.push(at);
            }
        }
    },
    due: |event_loop| next_start(event_loop),
    ready: |event_loop, entries| {
        for (index, entry) in entries.enumerate() {
            if event_loop.polled.readable(entry) {
                event_loop.program_ended(event_loop.programs.watched[index]);
            }
        }
        let now = event_loop.now();
        for at in 0..event_loop.programs.list.len() {
            let due = event_loop.programs.list[at].restart.next;
            if due.is_some_and(|due| due <= now) {
                event_loop.start_due(at);
            }
        }
    },
};

fn next_start(event_loop: &EventLoop) -> Option<Duration> {
    let list = event_loop.programs.list.iter();
    list.filter_map(|p| p.restart.next).min()
}

#[cfg(test)]
mod tests;
