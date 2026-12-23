//! Opening the windows of before a restart again, and keeping a note of the
//! open ones for the next: a while after something changed it is written, by
//! a thread of its own (`backend/state_file.rs`). Writing it changes nothing
//! here, so it is no input. While windows still come back the old one stays:
//! it says more than the few that are there.

use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Duration;

use layout::WindowId;

use super::sources::Source;
use super::{EventLoop, Input};
use crate::backend::control::peer;
use crate::backend::state_file::{self, Note};
use crate::config;
use crate::log::Level;
use crate::reopen::{self, Due, MOST_WINDOWS, Plan, Session, Starts, Window};
use crate::server::Whose;

#[derive(Default)]
pub(super) struct Reopening {
    /// Where the note is kept; `None` keeps none.
    file: Option<PathBuf>,
    due: Due,
    /// What the file was last given.
    written: Option<Note>,
    writer: Option<JoinHandle<()>>,
    phase: Phase,
}

/// How far the windows of before are back.
#[derive(Default)]
enum Phase {
    /// Being read; they come once the screen shows the session.
    Waiting(JoinHandle<Option<Plan>>),
    Coming(Starts),
    #[default]
    Over,
}

/// Tells processes apart while a note is made.
#[derive(PartialEq)]
enum Process<'a> {
    Known(u32),
    /// Which of the X11 programs it is only the app id tells.
    X11(&'a str),
    /// Not told of by the kernel: each window counts alone.
    Unknown(WindowId),
}

impl EventLoop {
    /// Remembers the open windows in `file` from now on.
    pub fn remember_windows(&mut self, file: PathBuf) {
        self.reopening.file = Some(file);
    }

    /// Opens the windows remembered there again, once there is a monitor and
    /// no lock, or none any more; by the desktop entries in `folders`.
    pub fn reopen_windows(&mut self, folders: Vec<PathBuf>) {
        let Some(file) = self.reopening.file.clone() else {
            return;
        };
        match state_file::start_reading(file, folders) {
            Ok(reader) => self.reopening.phase = Phase::Waiting(reader),
            Err(error) => {
                crate::log!(Level::Warn, "no windows are opened again: {error}");
            }
        }
    }

    fn reopening_due(&self) -> Option<Duration> {
        match &self.reopening.phase {
            Phase::Waiting(_) => {
                let ready = !self.server.shared.lock.covered()
                    && self.listener.is_some()
                    && self.desktop.monitors().next().is_some();
                ready.then_some(Duration::ZERO)
            }
            Phase::Coming(starts) => starts.due(self.now(), |start| self.came(start)),
            Phase::Over => self.reopening.due.at(),
        }
    }

    fn reopening_ready(&mut self) {
        match std::mem::take(&mut self.reopening.phase) {
            Phase::Waiting(reader) => {
                // Long done, but for a session with no lock at its start,
                // which shows nothing yet that could stand still.
                let Some(plan) = reader.join().ok().flatten() else {
                    return self.reopening.due.changed(self.now(), false);
                };
                crate::log!(Level::Info, "{} programs start again", plan.starts.len());
                self.reopening.phase = Phase::Coming(Starts::new(plan.starts));
                let mut text = String::new();
                reopen::write(&plan.session, &mut text);
                reopen::end(&mut text);
                self.input(Input::Reopen(text));
            }
            Phase::Coming(mut starts) => {
                let now = self.now();
                while let Some((start, argv)) = starts.next(now, |start| self.came(start)) {
                    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
                    let mark = (config::REOPENED_VARIABLE, start.to_string());
                    self.run_detached(&argv, Some(mark));
                }
                self.reopening.phase = Phase::Coming(starts);
            }
            Phase::Over => self.write_note(),
        }
    }

    fn came(&self, start: u32) -> bool {
        self.desktop.returning().is_none_or(|r| r.came(start))
    }

    /// The input that begins it, of this run or a recorded one.
    pub(super) fn reopen(&mut self, session: &str) {
        match reopen::parse(session) {
            Ok(session) => self.desktop.reopen(&session),
            Err(error) => crate::log!(Level::Warn, "no windows are opened again: {error}"),
        }
    }

    /// After every arranging: whether there is something to write down.
    pub(super) fn note_moves(&mut self) {
        let mut moved = self.desktop.take_moved();
        if !matches!(self.reopening.phase, Phase::Over) {
            let coming = matches!(self.reopening.phase, Phase::Coming(_));
            if !coming || self.desktop.returning().is_some() {
                return;
            }
            self.reopening.phase = Phase::Over;
            moved.any = true;
        }
        if moved.any && self.reopening.file.is_some() {
            let now = self.server.shared.now;
            self.reopening.due.changed(now, moved.closed);
        }
    }

    /// Asked to end by a signal, as at a shutdown: apps may be ending too, so
    /// what was written before is kept.
    pub(super) fn keep_note(&mut self) {
        self.reopening.file = None;
        self.reopening.due.done();
    }

    /// The end of a run: a quit in order leaves the windows as they are now.
    pub(super) fn last_note(&mut self) {
        let writer = self.reopening.writer.take();
        // It told of its failure itself, if it had one.
        let _ = writer.map(JoinHandle::join);
        let Some(file) = self.reopening.file.take() else {
            return;
        };
        let coming = !matches!(self.reopening.phase, Phase::Over);
        if coming || self.failed.is_some() || self.reopening.due.at().is_none() {
            return;
        }
        if let Err(error) = state_file::write(&file, self.note()) {
            crate::log!(Level::Warn, "the open windows are not remembered: {error}");
        }
    }

    fn write_note(&mut self) {
        let Some(file) = self.reopening.file.clone() else {
            return self.reopening.due.done();
        };
        let now = self.now();
        if self
            .reopening
            .writer
            .as_ref()
            .is_some_and(|w| !w.is_finished())
        {
            return self.reopening.due.again(now);
        }
        self.reopening.due.done();
        let note = self.note();
        if self.reopening.written.as_ref() == Some(&note) {
            return;
        }
        match state_file::start(file, note.clone()) {
            Ok(writer) => {
                self.reopening.writer = Some(writer);
                self.reopening.written = Some(note);
            }
            Err(error) => {
                crate::log!(Level::Warn, "the open windows are not remembered: {error}");
            }
        }
    }

    /// The open windows as they are now.
    fn note(&self) -> Note {
        let mut session = self.arrangement();
        let layout = self.desktop.layout();
        let mut processes: Vec<Process<'_>> = Vec::new();
        for (window, seat) in layout.seats() {
            let client = self.desktop.client_of(window);
            let Some((app, whose)) = client.and_then(|c| self.server.remembered(c)) else {
                continue;
            };
            let process = match whose {
                Whose::X11 => Process::X11(app),
                Whose::Process(socket) => {
                    peer::process(socket).map_or(Process::Unknown(window), Process::Known)
                }
            };
            let number = processes.iter().position(|p| *p == process);
            let number = number.unwrap_or_else(|| {
                processes.push(process);
                processes.len() - 1
            });
            let workspace = layout.workspace(seat.workspace);
            session.windows.push(Window {
                app: app.to_owned(),
                process: number as u32,
                workspace: workspace.map_or("", |w| w.name()).to_owned(),
                stand: seat.stand,
                fullscreen: seat.fullscreen,
                focused: seat.focused,
            });
            if session.windows.len() == MOST_WINDOWS {
                break;
            }
        }
        let mut text = String::new();
        reopen::write(&session, &mut text);
        let known = processes.iter().zip(0..).filter_map(|(p, number)| match p {
            Process::Known(process) => Some((number, *process)),
            _ => None,
        });
        Note {
            text,
            processes: known.collect(),
        }
    }

    /// The monitors and workspaces as they are now, with no window yet.
    fn arrangement(&self) -> Session {
        let layout = self.desktop.layout();
        let name = |ws| layout.workspace(ws).map(|w| w.name().to_owned());
        let shown = layout.shown();
        let shown = shown.filter_map(|ws| Some((layout.workspace_monitor(ws)?.clone(), name(ws)?)));
        let homes = (0..layout.workspaces().len()).map(layout::WorkspaceId);
        let homes = homes.filter_map(|ws| Some((name(ws)?, layout.workspace_monitor(ws)?.clone())));
        Session {
            shown: shown.collect(),
            homes: homes.collect(),
            focus: name(layout.current_workspace()),
            ..Session::default()
        }
    }
}

/// Due only while windows are to be opened again or a change is not written
/// down.
pub(super) const REOPEN: Source = Source {
    inputs_only: true,
    closes: false,
    watch: |_| {},
    due: EventLoop::reopening_due,
    ready: |event_loop, _| event_loop.reopening_ready(),
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use crate::server::Settings;

    /// With a change not yet written down.
    fn changed(file: PathBuf) -> EventLoop {
        let mut event_loop = EventLoop::headless(Settings::default());
        event_loop.remember_windows(file);
        event_loop.reopening.due.changed(event_loop.now(), false);
        event_loop
    }

    #[test]
    fn accepts_a_last_note_at_a_quit() {
        let dir = Scratch::beside_the_tests("reopen");
        changed(dir.join("note")).last_note();
        assert!(dir.join("note").exists());
    }

    #[test]
    fn rejects_a_last_note_after_a_signal_and_after_a_failure() {
        let dir = Scratch::beside_the_tests("reopen");
        let mut signalled = changed(dir.join("note"));
        signalled.keep_note();
        signalled.last_note();
        let mut failed = changed(dir.join("note"));
        failed.fail(std::io::Error::other("a test"));
        failed.last_note();
        assert!(!dir.join("note").exists());
    }
}
