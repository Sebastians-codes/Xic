//! What the loop waits for: one fixed table of sources (PLAN.md,
//! Extensibility 8). A source says which sockets to watch and when it next
//! needs a turn without one, and handles its own turn; the loop knows none of
//! them by name. A new source is a new entry here and its functions, not an
//! edit to `turn`. What a source finds goes in through `EventLoop::input`, so
//! recording and replay see all of it.

use std::io;
use std::ops::Range;
use std::os::fd::AsFd;
use std::time::Duration;

use wire::conn::Fill;

use super::children::CHILDREN;
use super::control::CONTROL;
use super::hardware::HARDWARE;
use super::keymap::KEYMAP;
use super::night::NIGHT;
use super::portal::PORTAL;
use super::programs::PROGRAMS;
use super::reopen::REOPEN;
use super::signals::SIGNALS;
use super::traced::TRACED;
use super::tty::DISPLAY;
use super::xwayland::XWAYLAND;
use super::{Backend, EventLoop, Input};
use crate::backend::cpu_time;
use crate::backend::listener::Listener;
use crate::log::Level;
use crate::server::ClientId;

pub(super) struct Source {
    /// Adds the sockets it wants watched now to the poll set; none while it
    /// is off.
    pub watch: fn(&mut EventLoop),
    /// When it needs a turn though no socket is ready; `None` while unarmed.
    pub due: fn(&EventLoop) -> Option<Duration>,
    /// Its turn: one of its entries in the poll set is ready, or it is due.
    pub ready: fn(&mut EventLoop, Range<usize>),
    /// Whether all it changes is through inputs, or disturbs `rest` itself.
    pub inputs_only: bool,
    /// Whether its turn may close what the loop waits for, other than a
    /// fence or a client.
    pub closes: bool,
}

/// In the order they are handled: the GPU ahead of the host, whose events may
/// change what is watched; what arrived before what has come due, which it
/// may have disarmed; and new clients last.
// Clients before programs: a locker's connection is seen to end before its
// process is.
pub(super) static SOURCES: [Source; 18] = [
    GPU, DISPLAY, HARDWARE, KEYMAP, HOST, CLIENTS, HELD, TIMERS, XWAYLAND, PROGRAMS, CHILDREN,
    CONTROL, LISTENER, PORTAL, NIGHT, REOPEN, SIGNALS, TRACED,
];

/// The frame a backend waits for the GPU to finish, while it does.
pub(super) const GPU: Source = Source {
    inputs_only: false,
    closes: false,
    watch: |event_loop| {
        let deferred = event_loop.server.releases_deferred();
        if let Some(fence) = event_loop.backend.gpu_wait(deferred) {
            event_loop.polled.watch_fleeting(fence);
        }
    },
    due: never,
    ready: |event_loop, entries| {
        if !event_loop.polled.readable(entries.start) {
            return;
        }
        event_loop.latency.mark("gpu", format_args!(""));
        if let Err(error) = event_loop.backend.gpu_signalled() {
            event_loop.fail(error);
        }
        if !event_loop.backend.reads_clients() {
            event_loop.server.release_pins();
        }
        event_loop.tell_reading();
    },
};

/// The compositor the nested backend runs in.
pub(super) const HOST: Source = Source {
    inputs_only: false,
    closes: false,
    watch: |event_loop| {
        if let Backend::Nested(nested) = &event_loop.backend {
            event_loop.polled.watch(nested.as_fd(), nested.pending());
        }
    },
    due: never,
    ready: |event_loop, entries| {
        // Room to write is used by presenting.
        if event_loop.polled.readable(entries.start) {
            event_loop.input(Input::Host);
        }
    },
};

/// Every client's socket.
pub(super) const CLIENTS: Source = Source {
    inputs_only: false,
    closes: false,
    watch: |event_loop| {
        event_loop.watched.clear();
        for (id, client) in event_loop.server.clients() {
            let (socket, writing) = (client.conn.as_fd(), client.conn.pending() > 0);
            match client.stalled() {
                // Its requests wait, so its socket is left unread.
                true => event_loop.polled.watch_unread(socket, writing),
                false => event_loop.polled.watch(socket, writing),
            }
            event_loop.watched.push((id, client.stalled()));
        }
    },
    due: never,
    ready: |event_loop, entries| {
        for (index, at) in entries.enumerate() {
            let (id, stalled) = event_loop.watched[index];
            if event_loop.polled.writable(at) {
                event_loop.input(Input::Writable(id));
            }
            if event_loop.polled.readable(at) {
                // An unread socket only ever tells of a hang-up.
                event_loop.input(match stalled {
                    true => Input::Gone(id),
                    false => Input::Readable(id),
                });
            }
        }
    },
};

/// What the held commits of clients wait for.
pub(super) const HELD: Source = Source {
    inputs_only: false,
    closes: false,
    watch: |event_loop| {
        event_loop.held.clear();
        for (id, client) in event_loop.server.clients() {
            for (surface, wait) in client.held_fences() {
                event_loop.polled.watch_fleeting(wait);
                event_loop.held.push((id, surface));
            }
        }
    },
    due: never,
    ready: |event_loop, entries| {
        for (index, at) in entries.enumerate() {
            if event_loop.polled.readable(at) {
                let (id, surface) = event_loop.held[index];
                event_loop.input(Input::Ready(id, surface));
            }
        }
    },
};

/// What happens by time alone, armed only while something waits for it: a
/// held key repeating, a ping waiting too long for its answer, a commit
/// waiting for its time, the user about to count as idle, a capture of a
/// pointer that moved sooner than a refresh after the last, and an arranging
/// that stopped with more to do.
pub(super) const TIMERS: Source = Source {
    inputs_only: false,
    closes: false,
    watch: |_| {},
    due: |event_loop| {
        let due = [
            event_loop.desktop.deadline(),
            event_loop.held_due(),
            event_loop.server.ping_deadline(),
            event_loop.server.commit_deadline(),
            event_loop.server.idle_deadline(),
            event_loop.server.pin_deadline(),
            event_loop.capturing.deadline(),
            event_loop.rest.unfinished().then_some(Duration::ZERO),
        ];
        due.into_iter().flatten().min()
    },
    ready: |event_loop, _| {
        event_loop.input(Input::Due);
    },
};

/// The socket new clients connect to.
pub(super) const LISTENER: Source = Source {
    inputs_only: false,
    closes: true,
    watch: |event_loop| {
        let clients = event_loop.server.clients().count();
        // A client that left freed a descriptor.
        event_loop.refusing = event_loop.refusing.filter(|&before| clients >= before);
        let listener = event_loop.listener.as_ref();
        if let Some(listener) = listener.filter(|_| event_loop.refusing.is_none()) {
            event_loop.polled.watch(listener.as_fd(), false);
        }
    },
    due: never,
    ready: |event_loop, _| event_loop.accept(),
};

fn never(_: &EventLoop) -> Option<Duration> {
    None
}

impl EventLoop {
    /// A turn waiting for these sources.
    pub(super) fn turn_with<const N: usize>(
        &mut self,
        sources: &[Source; N],
        timeout: Option<Duration>,
    ) -> io::Result<usize> {
        // Anything queued outside a turn goes out before we sleep.
        let start = self.latency.start();
        self.flush_clients();
        self.latency.slow("flush", 0, start);
        self.present()?;
        let start = self.latency.start();
        self.polled.clear();
        // Which entries of the poll set are each source's.
        let entries: [Range<usize>; N] = std::array::from_fn(|index| {
            let first = self.polled.len();
            (sources[index].watch)(self);
            first..self.polled.len()
        });
        self.latency.slow("watch", 0, start);
        let probe = crate::log::frame_trace().then(|| {
            let queued = cpu_time::scheduled().unwrap_or_default().1;
            (
                self.now(),
                self.deadline(sources),
                queued,
                cpu_time::thread(),
            )
        });
        let limit = [timeout, self.until_due(sources)];
        self.latency.flush();
        self.latency.sleep();
        let same = self.rest.same_files(self.now());
        let ready = self
            .polled
            .wait_kept(limit.into_iter().flatten().min(), same)?;
        self.latency.woke(ready);
        let now = self.now();
        let probe = probe.map(|p| (p, cpu_time::scheduled().unwrap_or_default().1));
        let due = self.deadline(sources).is_some_and(|due| due <= now);
        if ready > 0 || due {
            self.wakeups.record();
            self.input(Input::Clock(now));
        }
        for (index, (source, entries)) in sources.iter().zip(entries).enumerate() {
            let polled = &self.polled;
            let active = entries
                .clone()
                .any(|at| polled.readable(at) || polled.writable(at));
            // Asked only now: what came before may have disarmed it.
            if active || (source.due)(self).is_some_and(|due| due <= now) {
                let start = self.latency.start();
                if !source.inputs_only {
                    self.rest.disturb();
                }
                if source.closes {
                    self.rest.closed();
                }
                (source.ready)(self, entries);
                self.latency.slow("source", index, start);
            }
        }
        self.flush_clients();
        let start = self.latency.start();
        // A client lost while writing takes its windows along, by a wish.
        self.arrange_again();
        self.record_answers();
        self.note_departures();
        self.latency.slow("arrange", 0, start);
        self.present()?;
        if let Some(((asked, due, before, cpu), woken)) = probe {
            let queued = [
                woken.saturating_sub(before),
                cpu_time::scheduled()
                    .unwrap_or_default()
                    .1
                    .saturating_sub(woken),
            ];
            let ran = cpu_time::thread().saturating_sub(cpu);
            crate::server::frame_trace::turn(asked, due, now, self.now(), queued, ran);
        }
        Ok(ready)
    }

    /// Writes what is queued for every client, and says so in the latency
    /// trace.
    pub(super) fn flush_clients(&mut self) {
        self.server.flush_all();
        self.latency.sent();
    }

    /// The earliest time a source wants a turn without any socket.
    fn deadline(&self, sources: &[Source]) -> Option<Duration> {
        sources.iter().filter_map(|s| (s.due)(self)).min()
    }

    /// How long until a source is due, if any waits for a time.
    pub(super) fn until_due(&self, sources: &[Source]) -> Option<Duration> {
        Some(self.deadline(sources)?.saturating_sub(self.now()))
    }

    /// Takes every client waiting at the socket.
    fn accept(&mut self) {
        loop {
            match self.listener.as_ref().map(Listener::accept) {
                Some(Ok(Some(socket))) => {
                    if let Err(error) = self.take_client(socket) {
                        crate::log!(Level::Warn, "a client could not be taken: {error}");
                    }
                }
                Some(Err(error)) => {
                    crate::log!(Level::Warn, "cannot accept clients: {error}");
                    self.refusing = Some(self.server.clients().count());
                    return;
                }
                _ => return,
            }
        }
    }

    /// A client's socket had something: reads it, recording what came.
    pub(super) fn readable(&mut self, id: ClientId) {
        if self.server.read(id) != Some(Fill::Read) {
            return;
        }
        if let Some(recorder) = &mut self.recorder
            && let Some(client) = self.server.client(id)
            && let Err(error) = recorder.received(client.number, &client.conn)
        {
            crate::log!(Level::Error, "recording stopped: {error}");
            self.recorder = None;
        }
        self.server.dispatch(id);
        if let Some(client) = self.server.client(id) {
            self.latency.read(client.number);
        }
    }
}

#[cfg(test)]
mod tests;
