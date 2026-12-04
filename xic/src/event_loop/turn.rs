//! One turn: what is watched, the wait, and the inputs what happened turns
//! into.

use std::io;
use std::os::fd::AsFd;
use std::time::Duration;

use super::{Backend, EventLoop, Input};
impl EventLoop {
    /// Fills the poll set: the listening socket, if watched, the nested
    /// backend's host and GPU, if any, the clients, then what held commits
    /// wait for. Returns whether the listening socket is in it.
    fn watch_sockets(&mut self) -> bool {
        let clients = self.server.clients().count();
        // A client that left freed a descriptor.
        self.refusing = self.refusing.filter(|&before| clients >= before);
        self.polled.clear();
        self.watched.clear();
        self.held.clear();
        let listener = self.listener.as_ref().filter(|_| self.refusing.is_none());
        if let Some(listener) = listener {
            self.polled.watch(listener.as_fd(), false);
        }
        if let Backend::Nested(nested) = &self.backend {
            self.polled.watch(nested.as_fd(), nested.pending());
            if let Some(fence) = nested.gpu_wait() {
                self.polled.watch(fence, false);
            }
        }
        for (id, client) in self.server.clients() {
            let (socket, writing) = (client.conn.as_fd(), client.conn.pending() > 0);
            match client.held() {
                // Its requests wait, so its socket is left unread.
                Some(_) => self.polled.watch_unread(socket, writing),
                None => self.polled.watch(socket, writing),
            }
            self.watched.push(id);
        }
        for (id, client) in self.server.clients() {
            if let Some(wait) = client.held() {
                self.polled.watch(wait, false);
                self.held.push(id);
            }
        }
        listener.is_some()
    }

    /// Waits for something to happen, at most `timeout` (`None`: as long as
    /// it takes), handles it and sends what that produced. Returns how many
    /// sockets were ready.
    pub fn turn(&mut self, timeout: Option<Duration>) -> io::Result<usize> {
        // Anything queued outside a turn goes out before we sleep.
        self.server.flush_all();
        self.present()?;
        let listening = self.watch_sockets();
        // Where the clients' entries start.
        let host = usize::from(listening);
        let nested = matches!(self.backend, Backend::Nested(_));
        let gpu = match &self.backend {
            Backend::Nested(nested) => usize::from(nested.gpu_wait().is_some()),
            Backend::Headless(_) => 0,
        };
        let first = host + usize::from(nested) + gpu;
        let limit = [timeout, self.sleep_limit()].into_iter().flatten().min();
        let ready = self.polled.wait(limit)?;
        let now = self.now();
        let due = self.deadline().is_some_and(|due| due <= now);
        if ready > 0 || due {
            self.wakeups.record();
            self.input(Input::Clock(now));
        }
        // Ahead of the host, whose events may change what is watched.
        if gpu > 0
            && self.polled.readable(host + 1)
            && let Backend::Nested(nested) = &mut self.backend
        {
            nested.gpu_signalled();
        }
        if nested && self.polled.readable(host) {
            self.input(Input::Host);
        }
        for index in 0..self.watched.len() {
            let id = self.watched[index];
            if self.polled.writable(first + index) {
                self.input(Input::Writable(id));
            }
            if self.polled.readable(first + index) {
                // An unread socket only ever tells of a hang-up.
                let held = self.held.contains(&id);
                self.input(if held {
                    Input::Gone(id)
                } else {
                    Input::Readable(id)
                });
            }
        }
        let waits = first + self.watched.len();
        for index in 0..self.held.len() {
            if self.polled.readable(waits + index) {
                self.input(Input::Ready(self.held[index]));
            }
        }
        // After what arrived: a key released just now repeats no more.
        if self.deadline().is_some_and(|due| due <= now) {
            self.input(Input::Due);
        }
        if listening && self.polled.readable(0) {
            self.accept();
        }
        self.server.flush_all();
        // A client lost while writing takes its windows along.
        self.arrange();
        self.note_departures();
        self.present()?;
        Ok(ready)
    }
}
