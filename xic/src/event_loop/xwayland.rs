//! Keeping X11 programs served: `xwayland-satellite` runs beside xic as an
//! ordinary client, is started again when it ends, less and less often while
//! it keeps ending at once, and is given up after too many such ends.

use std::path::PathBuf;
use std::time::Duration;

use super::EventLoop;
use super::sources::Source;
use crate::backend::satellite::{self, Satellite};
use crate::log::Level;

/// The wait before the first new start, doubled for each end that follows
/// soon, up to the most.
const FIRST: Duration = Duration::from_secs(1);
const MOST: Duration = Duration::from_secs(30);
/// Running this long, it ended for a reason of its own: waits start over.
const SETTLED: Duration = Duration::from_secs(60);
/// So many ends at once in a row, and it is left alone.
const GIVE_UP: u32 = 8;

#[derive(Debug, Default)]
struct Restart {
    quick: u32,
    started: Duration,
    /// When to start again, while waiting to.
    next: Option<Duration>,
}

impl Restart {
    fn started(&mut self, now: Duration) {
        (self.started, self.next) = (now, None);
    }

    /// It ended, or could not be started: when to try again, if ever.
    fn ended(&mut self, now: Duration) -> Option<Duration> {
        if now.saturating_sub(self.started) >= SETTLED {
            self.quick = 0;
        }
        self.quick += 1;
        let wait = FIRST
            .saturating_mul(1 << (self.quick - 1).min(16))
            .min(MOST);
        self.next = (self.quick <= GIVE_UP).then(|| now + wait);
        self.next
    }
}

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
            event_loop
                .polled
                .watch(std::os::fd::AsFd::as_fd(running), false);
        }
    },
    due: |event_loop| event_loop.xwayland.restart.next,
    ready: |event_loop, entries| {
        let ended = entries.clone().any(|at| event_loop.polled.readable(at));
        event_loop.satellite_turn(ended);
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn accepts_new_starts_after_longer_and_longer_waits_up_to_the_most() {
        let mut restart = Restart::default();
        let mut now = Duration::ZERO;
        let waits: Vec<u64> = (0..GIVE_UP)
            .map(|_| {
                restart.started(now);
                let next = restart.ended(now).expect("another start");
                let wait = (next - now).as_secs();
                now = next;
                wait
            })
            .collect();
        assert_eq!(waits, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn rejects_a_start_after_too_many_quick_ends_and_forgets_them_after_a_long_run() {
        let mut restart = Restart::default();
        for _ in 0..GIVE_UP {
            restart.started(Duration::ZERO);
            restart.ended(Duration::ZERO);
        }
        restart.started(Duration::ZERO);
        assert_eq!(restart.ended(secs(59)), None);
        restart.started(secs(100));
        assert_eq!(restart.ended(secs(160)), Some(secs(161)));
    }
}
