//! What plays: one thing at a time, the one asked for last. Whatever is asked
//! for, and however often, no more programs run for it than one player's: what
//! was asked for before is ended at once, not when it next looks, and what
//! never began never does.

use std::io::Read;
use std::ops::{Deref, DerefMut};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// `T` is what can be asked for.
pub struct Stage<T> {
    now: Mutex<Now<T>>,
    news: Condvar,
}

struct Now<T> {
    /// Counts what was asked for, stops among it: all but the last is over.
    turn: u64,
    next: Option<(u64, T)>,
    /// The programs that run for the turn.
    running: Vec<u32>,
    closed: bool,
}

/// A program that runs for a turn, and no longer than it.
pub struct Program<T> {
    child: Child,
    stage: Arc<Stage<T>>,
}

impl<T> Default for Stage<T> {
    fn default() -> Self {
        let now = Now { turn: 0, next: None, running: Vec::new(), closed: false };
        Stage { now: Mutex::new(now), news: Condvar::new() }
    }
}

impl<T> Stage<T> {
    fn now(&self) -> MutexGuard<'_, Now<T>> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn turn(&self, next: Option<T>) -> u64 {
        let mut now = self.now();
        now.turn += 1;
        let turn = now.turn;
        now.next = next.map(|what| (turn, what));
        for &pid in &now.running {
            // SAFETY: it is a child of ours that nobody has waited for: that
            // is done only once it is off this list, which we hold.
            unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
        }
        self.news.notify_all();
        turn
    }

    /// Ends what runs.
    pub fn stop(&self) -> u64 {
        self.turn(None)
    }

    /// Ends what runs, for `what` instead.
    pub fn ask(&self, what: T) -> u64 {
        self.turn(Some(what))
    }

    /// Nothing is played any more.
    pub fn close(&self) {
        self.now().closed = true;
        self.stop();
    }

    /// Waits for the next thing asked for; `None` once it is closed.
    pub fn next(&self) -> Option<(u64, T)> {
        let mut now = self.now();
        loop {
            if now.closed {
                return None;
            }
            if let Some(next) = now.next.take() {
                return Some(next);
            }
            now = self.news.wait(now).unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn wants(&self, turn: u64) -> bool {
        self.now().turn == turn
    }

    /// Starts `command` for `turn`; `None` if that is over, or it cannot be.
    pub fn start(self: &Arc<Self>, turn: u64, mut command: Command) -> Option<Program<T>> {
        if !self.wants(turn) {
            return None;
        }
        let child = command.spawn().ok()?;
        let program = Program { child, stage: self.clone() };
        // It may have ended while the program started; then dropping it does.
        let mut now = self.now();
        if now.turn != turn {
            drop(now);
            return None;
        }
        now.running.push(program.child.id());
        drop(now);
        Some(program)
    }

    /// All that `command` says, if it ends well and in its turn.
    pub fn output(self: &Arc<Self>, turn: u64, mut command: Command) -> Option<Vec<u8>> {
        command.stdout(Stdio::piped());
        let mut program = self.start(turn, command)?;
        let mut said = Vec::new();
        program.stdout.take()?.read_to_end(&mut said).ok()?;
        program.finish().then_some(said)
    }
}

impl<T> Program<T> {
    /// Off the list: from here on only we may end it.
    fn let_go(&self) {
        self.stage.now().running.retain(|&pid| pid != self.child.id());
    }

    /// Waits until it ends by itself, or its turn does; whether it did well.
    pub fn finish(mut self) -> bool {
        // Only told of its end, not rid of it: until it is off the list it can
        // be ended, and its number is nobody else's.
        loop {
            // SAFETY: zeroes are a siginfo, which the kernel writes to; the
            // program is a child of ours that nobody has waited for.
            let told = unsafe {
                let mut info: libc::siginfo_t = std::mem::zeroed();
                libc::waitid(libc::P_PID, self.child.id(), &mut info, libc::WEXITED | libc::WNOWAIT)
            };
            if told == 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                break;
            }
        }
        self.let_go();
        self.child.wait().is_ok_and(|s| s.success())
    }
}

impl<T> Deref for Program<T> {
    type Target = Child;
    fn deref(&self) -> &Child {
        &self.child
    }
}

impl<T> DerefMut for Program<T> {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.child
    }
}

impl<T> Drop for Program<T> {
    fn drop(&mut self) {
        self.let_go();
        // One that ended already is only waited for.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn sleeper() -> Command {
        let mut sleep = Command::new("sleep");
        sleep.arg("20");
        sleep
    }

    fn stage() -> Arc<Stage<u8>> {
        Arc::default()
    }

    #[test]
    fn only_what_was_asked_for_last_is_played() {
        let stage = stage();
        for what in 1..=9 {
            stage.ask(what);
        }
        assert_eq!(stage.next(), Some((9, 9)));
        assert!(stage.wants(9));
        stage.ask(1);
        stage.stop();
        assert!(!stage.wants(9) && !stage.wants(10) && stage.wants(11));
        stage.close();
        assert_eq!(stage.next(), None);
    }

    /// One that has said nothing yet, as an ffmpeg that is still looking for
    /// its first picture, does not wait for that.
    #[test]
    fn a_program_ends_with_its_turn_though_it_says_nothing() {
        let stage = stage();
        let ends: [fn(&Stage<u8>); 3] = [
            |s| {
                s.stop();
            },
            |s| {
                s.ask(2);
            },
            Stage::close,
        ];
        for end in ends {
            let turn = stage.ask(1);
            let mut program = stage.start(turn, sleeper()).unwrap();
            assert!(program.try_wait().unwrap().is_none());
            let start = Instant::now();
            end(&stage);
            assert!(!program.finish());
            assert!(start.elapsed() < Duration::from_secs(1));
        }
    }

    /// As one that plays the last of a sound, on a sound server that hangs.
    #[test]
    fn a_program_waited_for_ends_with_its_turn_too() {
        let stage = stage();
        let turn = stage.ask(1);
        let program = stage.start(turn, sleeper()).unwrap();
        let start = Instant::now();
        let waits = std::thread::spawn(move || program.finish());
        while start.elapsed() < Duration::from_millis(50) {
            std::thread::yield_now();
        }
        assert!(!waits.is_finished());
        stage.stop();
        assert!(!waits.join().unwrap() && start.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn rejects_a_program_whose_turn_is_over() {
        let stage = stage();
        let turn = stage.ask(1);
        stage.stop();
        assert!(stage.start(turn, sleeper()).is_none());
        assert!(stage.output(turn, sleeper()).is_none());
        assert!(stage.now().running.is_empty());
    }

    #[test]
    fn accepts_one_in_its_turn_and_gives_what_it_said() {
        let stage = stage();
        let turn = stage.ask(1);
        let mut echo = Command::new("echo");
        echo.arg("a");
        assert_eq!(stage.output(turn, echo).unwrap(), b"a\n");
        assert!(stage.output(turn, Command::new("false")).is_none());
        assert!(stage.now().running.is_empty());
    }

    #[test]
    fn a_program_let_go_of_is_ended() {
        let stage = stage();
        let turn = stage.ask(1);
        let program = stage.start(turn, sleeper()).unwrap();
        assert_eq!(stage.now().running, [program.id()]);
        let start = Instant::now();
        drop(program);
        assert!(stage.now().running.is_empty() && start.elapsed() < Duration::from_secs(1));
    }
}
