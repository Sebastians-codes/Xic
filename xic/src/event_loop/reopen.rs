//! Opening the windows of before a restart again, and keeping a note of the
//! open ones for the next: a while after something changed it is written, by
//! a thread of its own (`backend/state_file.rs`). Writing it changes nothing
//! here, so it is no input. While windows still come back the old one stays:
//! it says more than the few that are there.

mod note;

use std::io;
use std::path::PathBuf;
use std::thread::JoinHandle;
use std::time::Duration;

use super::sources::Source;
use super::{EventLoop, Input};
use crate::backend::state_file::{self, Note};
use crate::config;
use crate::log::Level;
use crate::reopen::{self, Due, Plan, Starts, TRIAL};

/// How often it is asked whether the thread is done that a beginning waits
/// for: only while one is at work, for some milliseconds.
const ASKED: Duration = Duration::from_millis(5);

#[derive(Default)]
pub(super) struct Reopening {
    /// Where the note is kept; `None` keeps none.
    file: Option<PathBuf>,
    due: Due,
    /// What the file was last given.
    written: Option<Note>,
    writer: Option<JoinHandle<()>>,
    phase: Phase,
    /// The setting is off, and what was noted is gone.
    off: bool,
    /// Ending on a signal.
    ending: bool,
    /// The desktop entries' folders.
    folders: Vec<PathBuf>,
}

/// No write outlives the loop it is of: it would make its folder again after
/// whoever ran the loop removed it.
impl Drop for Reopening {
    fn drop(&mut self) {
        let _ = self.writer.take().map(JoinHandle::join);
    }
}

/// How far the windows of before are back.
#[derive(Default)]
enum Phase {
    /// Being read; they come once the screen shows the session.
    Waiting {
        reader: JoinHandle<Option<Plan>>,
        /// Asked for by the user, not by a start.
        asked: bool,
    },
    /// Read, and being marked as tried: nothing starts before that is done,
    /// or a failure over it would not be known.
    Marking(Plan),
    /// `trial` until then the note is marked as being tried.
    Coming {
        starts: Starts,
        trial: Option<Duration>,
    },
    #[default]
    Over,
}

fn is_read(phase: &Phase) -> bool {
    matches!(phase, Phase::Waiting { reader, .. } if reader.is_finished())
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
        self.reopening.folders.clone_from(&folders);
        self.await_plan(state_file::start_reading(file, folders), false);
    }

    fn await_plan(&mut self, reader: io::Result<JoinHandle<Option<Plan>>>, asked: bool) {
        match reader {
            Ok(reader) => self.reopening.phase = Phase::Waiting { reader, asked },
            Err(error) => {
                crate::log!(Level::Warn, "no windows are opened again: {error}");
            }
        }
    }

    /// `xic reopen`: the windows that an earlier start left closed.
    pub(super) fn reopen_kept(&mut self) -> Result<String, String> {
        let file = self.reopening_file()?.clone();
        if !matches!(self.reopening.phase, Phase::Over) {
            return Err("windows are still being opened again".into());
        }
        if !state_file::kept(&file).exists() {
            return Err("there are no windows a start left closed".into());
        }
        let folders = self.reopening.folders.clone();
        self.await_plan(state_file::start_reading_kept(file, folders), true);
        Ok(String::new())
    }

    /// `xic reopen skip`: this session is not remembered.
    pub(super) fn skip_reopening(&mut self) -> Result<String, String> {
        self.reopening_file()?;
        self.forget_windows();
        self.reopening.file = None;
        Ok(String::new())
    }

    fn reopening_file(&self) -> Result<&PathBuf, String> {
        if self.server.shared.lock.covered() {
            return Err("the screen is locked".into());
        }
        if self.reopening.off {
            return Err("the setting reopen is off".into());
        }
        let file = self.reopening.file.as_ref();
        file.ok_or_else(|| "this session's windows are not remembered".into())
    }

    /// Removes every note and opens no more windows.
    fn forget_windows(&mut self) {
        self.reopening.due.done();
        self.reopening.written = None;
        let phase = std::mem::take(&mut self.reopening.phase);
        let Some(file) = self.reopening.file.clone() else {
            return;
        };
        self.on_the_disk(move || {
            // It renames notes itself.
            if let Phase::Waiting { reader, .. } = phase {
                let _ = reader.join();
            }
            state_file::forget(&file);
        });
    }

    /// Has a thread do `job` once the one before is done.
    fn on_the_disk(&mut self, job: impl FnOnce() + Send + 'static) {
        let before = self.reopening.writer.take();
        let started = state_file::off_the_loop(move || {
            let _ = before.map(JoinHandle::join);
            job();
        });
        match started {
            Ok(writer) => self.reopening.writer = Some(writer),
            Err(error) => crate::log!(Level::Warn, "the open windows' note stays: {error}"),
        }
    }

    /// The setting was changed.
    fn switch_reopening(&mut self) {
        self.reopening.off = !self.desktop.reopens();
        match self.reopening.off {
            true => self.forget_windows(),
            false if self.reopening.file.is_some() => {
                self.reopening.due.changed(self.now(), false);
            }
            false => {}
        }
    }

    fn reopening_due(&self) -> Option<Duration> {
        match &self.reopening.phase {
            Phase::Waiting { .. } => {
                let ready = !self.server.shared.lock.covered()
                    && self.listener.is_some()
                    && self.desktop.monitors().next().is_some();
                ready.then(|| self.once_done())
            }
            Phase::Marking(_) => Some(self.once_done()),
            Phase::Coming { starts, trial } => {
                let next = starts.due(self.now(), |start| self.came(start));
                next.into_iter().chain(*trial).min()
            }
            Phase::Over => self.reopening.due.at(),
        }
    }

    /// Whether windows are to come and only the disk is waited for.
    pub fn awaits_note(&self) -> bool {
        let coming = matches!(
            self.reopening.phase,
            Phase::Waiting { .. } | Phase::Marking(_)
        );
        coming && self.reopening_due().is_some()
    }

    /// Now, if the thread waited for is done, else in a moment.
    fn once_done(&self) -> Duration {
        let done = match &self.reopening.phase {
            Phase::Waiting { reader, .. } => reader.is_finished(),
            _ => self.disk_is_free(),
        };
        if done {
            Duration::ZERO
        } else {
            self.now() + ASKED
        }
    }

    fn disk_is_free(&self) -> bool {
        let writer = self.reopening.writer.as_ref();
        writer.is_none_or(JoinHandle::is_finished)
    }

    fn reopening_ready(&mut self) {
        match std::mem::take(&mut self.reopening.phase) {
            // The time it was asked for came first.
            waiting @ Phase::Waiting { .. } if !is_read(&waiting) => {
                self.reopening.phase = waiting;
            }
            marking @ Phase::Marking(_) if !self.disk_is_free() => {
                self.reopening.phase = marking;
            }
            Phase::Waiting { reader, asked } => {
                let Some(plan) = reader.join().ok().flatten() else {
                    return self.reopening.due.changed(self.now(), false);
                };
                if !asked && self.desktop.mod_held() {
                    return self.leave_closed();
                }
                self.mark_tried(asked);
                self.reopening.phase = Phase::Marking(plan);
            }
            Phase::Marking(plan) => {
                crate::log!(Level::Info, "{} programs start again", plan.starts.len());
                self.reopening.phase = Phase::Coming {
                    starts: Starts::new(plan.starts),
                    trial: Some(self.now() + TRIAL),
                };
                let mut text = String::new();
                reopen::write(&plan.session, &mut text);
                reopen::end(&mut text);
                self.input(Input::Reopen(text));
            }
            Phase::Coming { mut starts, trial } => {
                let now = self.now();
                while let Some((start, argv)) = starts.next(now, |start| self.came(start)) {
                    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
                    let mark = (config::REOPENED_VARIABLE, start.to_string());
                    self.run_detached(&argv, Some(mark));
                }
                let over = trial.is_some_and(|until| until <= now);
                let trial = trial.filter(|_| !over);
                self.reopening.phase = Phase::Coming { starts, trial };
                if over {
                    self.end_trial();
                }
            }
            Phase::Over => self.write_note(),
        }
    }

    /// Mod held as the session began: this once nothing is opened again.
    fn leave_closed(&mut self) {
        crate::log!(Level::Info, "Mod is held: no windows are opened again");
        self.reopening.due.changed(self.now(), false);
        if let Some(file) = self.reopening.file.clone() {
            self.on_the_disk(move || state_file::rename(&file, &state_file::kept(&file)));
        }
    }

    /// The note's new name, given on a thread.
    fn mark_tried(&mut self, asked: bool) {
        if let Some(file) = self.reopening.file.clone() {
            self.on_the_disk(move || {
                let from = if asked {
                    state_file::kept(&file)
                } else {
                    file.clone()
                };
                state_file::rename(&from, &state_file::trying(&file));
            });
        }
    }

    /// xic has not failed over the windows: their note is as any.
    fn end_trial(&mut self) {
        if let Some(file) = self.reopening.file.clone() {
            self.on_the_disk(move || state_file::rename(&state_file::trying(&file), &file));
        }
        // Which is not the last we wrote, if there is one.
        self.reopening.written = None;
        if self.desktop.returning().is_none() {
            self.reopening.phase = Phase::Over;
            self.reopening.due.changed(self.now(), false);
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
        moved.any |= std::mem::take(&mut self.server.shared.told_anew);
        if self.reopening.off == self.desktop.reopens() {
            self.switch_reopening();
        }
        if self.reopening.off {
            return;
        }
        if !matches!(self.reopening.phase, Phase::Over) {
            let done = matches!(self.reopening.phase, Phase::Coming { trial: None, .. });
            if !done || self.desktop.returning().is_some() {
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
        self.reopening.ending = true;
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
        if self.failed.is_some() || self.reopening.off {
            return;
        }
        let changed = match self.reopening.phase {
            Phase::Waiting { .. } => false,
            Phase::Marking(_) => {
                state_file::rename(&state_file::trying(&file), &file);
                false
            }
            Phase::Coming { trial, .. } => {
                if trial.is_some() {
                    state_file::rename(&state_file::trying(&file), &file);
                }
                self.desktop.returning().is_none()
            }
            Phase::Over => self.reopening.due.at().is_some(),
        };
        if self.reopening.ending || !changed {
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
        if !self.disk_is_free() {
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

    /// Its windows are being opened again.
    fn trying(file: &std::path::Path) -> EventLoop {
        std::fs::write(state_file::trying(file), "before").unwrap();
        let mut event_loop = changed(file.to_owned());
        event_loop.reopening.phase = Phase::Coming {
            starts: Starts::default(),
            trial: Some(TRIAL),
        };
        event_loop
    }

    #[test]
    fn accepts_a_signal_during_the_trial_as_no_failure() {
        let dir = Scratch::beside_the_tests("reopen");
        let file = dir.join("note");
        let mut signalled = trying(&file);
        signalled.keep_note();
        signalled.last_note();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "before");
    }

    #[test]
    fn rejects_an_error_during_the_trial_as_a_quit() {
        let dir = Scratch::beside_the_tests("reopen");
        let file = dir.join("note");
        let mut failed = trying(&file);
        failed.fail(std::io::Error::other("a test"));
        failed.last_note();
        assert!(!file.exists() && state_file::trying(&file).exists());
    }
}
