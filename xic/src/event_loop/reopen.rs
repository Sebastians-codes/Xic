//! Keeping a note of the open windows, to open them again after a restart: a
//! while after something changed it is written, by a thread of its own
//! (`backend/state_file.rs`). Writing it changes nothing here, so it is no
//! input.

use std::path::PathBuf;
use std::thread::JoinHandle;

use layout::WindowId;

use super::EventLoop;
use super::sources::Source;
use crate::backend::control::peer;
use crate::backend::state_file::{self, Note};
use crate::log::Level;
use crate::reopen::{self, Due, MOST_WINDOWS, Session, Window};
use crate::server::Whose;

#[derive(Default)]
pub(super) struct Reopening {
    /// Where the note is kept; `None` keeps none.
    file: Option<PathBuf>,
    due: Due,
    /// What the file was last given.
    written: Option<Note>,
    writer: Option<JoinHandle<()>>,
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

    /// After every arranging: whether there is something to write down.
    pub(super) fn note_moves(&mut self) {
        let moved = self.desktop.take_moved();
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
        if self.failed.is_some() || self.reopening.due.at().is_none() {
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

/// Due only while a change is not written down.
pub(super) const REOPEN: Source = Source {
    inputs_only: true,
    closes: false,
    watch: |_| {},
    due: |event_loop| event_loop.reopening.due.at(),
    ready: |event_loop, _| event_loop.write_note(),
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
