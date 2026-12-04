//! The privileged programs xic runs: each on a socket of its own, watched,
//! and started again as `config` says.

use std::os::fd::AsFd;
use std::time::Duration;

use super::EventLoop;
use super::restart::Restart;
use super::sources::Source;
use crate::backend::child::Child;
use crate::backend::trusted;
use crate::config::{self, Privileged};
use crate::log::Level;

struct Program {
    of: &'static Privileged,
    running: Option<Child>,
    restart: Restart,
}

#[derive(Default)]
pub(super) struct Programs {
    list: Vec<Program>,
    /// Reused every turn: whose each watched descriptor is.
    watched: Vec<usize>,
}

impl EventLoop {
    /// Runs a privileged program, unless it runs already.
    pub fn run_privileged(&mut self, of: &'static Privileged) {
        let list = &mut self.programs.list;
        let at = match list.iter().position(|p| p.of.name == of.name) {
            Some(at) => at,
            None => {
                list.push(Program {
                    of,
                    running: None,
                    restart: Restart::default(),
                });
                list.len() - 1
            }
        };
        if list[at].running.is_none() {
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
        let started = trusted::start(of.argv, |command| {
            command.env_remove("DISPLAY").envs(config::ENVIRONMENT);
        });
        let connected = started.and_then(|(child, socket)| {
            self.connect_trusted(socket)?;
            Ok(child)
        });
        match connected {
            Ok(child) => self.programs.list[at].running = Some(child),
            Err(error) => {
                crate::log!(Level::Warn, "{} could not be started: {error}", of.name);
                self.programs.list[at].restart.ended(now);
            }
        }
    }

    /// Program `at` has ended.
    fn program_ended(&mut self, at: usize) {
        let now = self.now();
        let Some(program) = self.programs.list.get_mut(at) else {
            return;
        };
        let Some(child) = program.running.take() else {
            return;
        };
        let ended = child.reap();
        let well = ended.as_ref().is_ok_and(|s| s.success());
        if well && !program.of.keep_running {
            return;
        }
        let how = ended.map_or_else(|e| e.to_string(), |s| s.to_string());
        let name = program.of.name;
        crate::log!(Level::Warn, "{name} ended: {how}");
        if program.restart.ended(now).is_none() {
            crate::log!(Level::Error, "{name} is given up: it kept ending at once");
        }
    }
}

/// Each running program's end, and the next new start that is due.
pub(super) const PROGRAMS: Source = Source {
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
                event_loop.start_program(at);
            }
        }
    },
};

fn next_start(event_loop: &EventLoop) -> Option<Duration> {
    let list = event_loop.programs.list.iter();
    list.filter_map(|p| p.restart.next).min()
}
