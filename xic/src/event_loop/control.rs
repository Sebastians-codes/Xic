//! The control socket's turn: each connection asks once, is answered and
//! closed. Nothing here waits: what cannot be written yet is written when the
//! socket takes it.

use std::io::{self, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;

use super::sources::Source;
use super::{EventLoop, Input};
use crate::backend::control::{ControlSocket, peer};
use crate::config;
use crate::control::{self, MOST_REQUEST, Request};
use crate::log::Level;
use crate::rules::Rule;
use crate::server::{Whereabouts, WindowRef};

/// Waiting at once, for the rest of a request or room for a reply; one more
/// closes the oldest, so that none that stalls can keep others out. One whose
/// request is there when it is taken is answered at once and never waits.
const MOST_ASKING: usize = 64;

struct Asking {
    stream: UnixStream,
    request: Vec<u8>,
    /// Empty until the request is whole; then what is still to be sent.
    reply: Vec<u8>,
    sent: usize,
}

#[derive(Default)]
pub(super) struct Asked {
    open: Vec<Asking>,
    /// Whether the socket itself was watched this turn.
    listening: bool,
}

impl Asking {
    /// Takes what has come. `Ok(true)` once a whole line is there.
    fn hear(&mut self) -> io::Result<bool> {
        let mut bytes = [0; 512];
        loop {
            match self.stream.read(&mut bytes) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(count) => self.request.extend_from_slice(&bytes[..count]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
            if self.request.contains(&b'\n') || self.request.len() > MOST_REQUEST {
                return Ok(true);
            }
        }
    }

    /// Sends what it can of the reply. `Ok(true)` once all of it is out.
    fn tell(&mut self) -> io::Result<bool> {
        while self.sent < self.reply.len() {
            match self.stream.write(&self.reply[self.sent..]) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(count) => self.sent += count,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(false),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }
}

impl EventLoop {
    /// The window rules windows are looked up in from now on.
    pub fn use_rules(&mut self, rules: &'static [Rule]) {
        self.server.shared.rules = rules;
    }

    /// What `xic windows` says.
    pub fn list_windows(&self) -> String {
        self.server.list_windows(|window| Whereabouts {
            monitor: self.desktop.connector_of(window),
            process: self.process_of(window),
            number: self.desktop.shell_number(window),
        })
    }

    /// The process a window's program runs as; none where the kernel does not
    /// say, as it names xic for those on a connection xic made.
    fn process_of(&self, window: WindowRef) -> Option<u32> {
        let process = peer::process(self.server.program(window)?).ok()?;
        (process != self.server.shared.process).then_some(process)
    }

    /// What `xic frames` says.
    pub fn list_frames(&self) -> String {
        self.server.list_frames()
    }

    /// Puts on the look a run starts with, one input a setting, so that a
    /// recording holds it: call once recording, if at all, has begun.
    pub fn start_look(&mut self) {
        self.input(Input::Rules);
        for (key, value) in config::LOOK {
            self.input(Input::Set {
                key: key.to_owned(),
                value: value.to_owned(),
            });
        }
    }

    fn control(&self) -> Option<&ControlSocket> {
        self.listener.as_ref().map(|l| l.control())
    }

    /// Does what a request line asks, and says how that went.
    fn answer(&mut self, request: &[u8]) -> Result<String, String> {
        let end = request.iter().position(|&b| b == b'\n');
        let line = end
            .filter(|&end| end < MOST_REQUEST)
            .map(|end| &request[..end]);
        let line = line.and_then(|line| str::from_utf8(line).ok());
        match Request::parse(line.ok_or("not a request")?)? {
            Request::Dump => Ok(format!("xic {}\n{}", crate::VERSION, self.dump())),
            Request::Windows => Ok(self.list_windows()),
            Request::Frames => Ok(self.list_frames()),
            Request::List => Ok(self.desktop.settings()),
            Request::Trace { seconds, what } => {
                self.trace(seconds, what);
                Ok(String::new())
            }
            Request::Reopen => self.reopen_kept(),
            Request::ReopenSkip => self.skip_reopening(),
            Request::Set { key, value } => {
                self.desktop.read_setting(&key, &value)?;
                self.input(Input::Set { key, value });
                Ok(String::new())
            }
        }
    }

    /// Goes on with a connection; true when it is to be closed.
    fn serve(&mut self, asking: &mut Asking) -> bool {
        if asking.reply.is_empty() {
            match asking.hear() {
                Ok(true) => {}
                Ok(false) => return false,
                Err(_) => return true,
            }
            let request = std::mem::take(&mut asking.request);
            let answer = self.answer(&request);
            asking.reply = control::reply(&answer);
        }
        !matches!(asking.tell(), Ok(false))
    }

    /// A new connection: served as far as it goes, and kept if it must wait.
    fn take(&mut self, stream: UnixStream) {
        let mut asking = Asking {
            stream,
            request: Vec::new(),
            reply: Vec::new(),
            sent: 0,
        };
        if self.serve(&mut asking) {
            return;
        }
        if self.asked.open.len() == MOST_ASKING {
            self.asked.open.remove(0);
        }
        self.asked.open.push(asking);
    }

    fn take_askers(&mut self) {
        loop {
            match self.control().map(ControlSocket::accept) {
                Some(Ok(Some(stream))) => self.take(stream),
                Some(Err(error)) => {
                    crate::log!(Level::Warn, "control socket: cannot accept: {error}");
                    self.refusing = Some(self.server.clients().count());
                    return;
                }
                _ => return,
            }
        }
    }
}

/// The control socket and everyone asking over it.
pub(super) const CONTROL: Source = Source {
    inputs_only: false,
    closes: true,
    watch: |event_loop| {
        let polled = &mut event_loop.polled;
        for asking in &event_loop.asked.open {
            match asking.reply.is_empty() {
                true => polled.watch(asking.stream.as_fd(), false),
                false => polled.watch_unread(asking.stream.as_fd(), true),
            }
        }
        let socket = event_loop.listener.as_ref().map(|l| l.control());
        let socket = socket.filter(|_| event_loop.refusing.is_none());
        event_loop.asked.listening = socket.is_some();
        if let Some(socket) = socket {
            polled.watch(socket.as_fd(), false);
        }
    },
    due: |_| None,
    ready: |event_loop, entries| {
        let first = entries.start;
        let open = event_loop.asked.open.len();
        // Backwards, so that the earlier ones stay where they were watched.
        for at in (0..open).rev() {
            let polled = &event_loop.polled;
            let ready = polled.readable(first + at) || polled.writable(first + at);
            if ready {
                let mut asking = event_loop.asked.open.remove(at);
                if !event_loop.serve(&mut asking) {
                    event_loop.asked.open.insert(at, asking);
                }
            }
        }
        if event_loop.asked.listening && event_loop.polled.readable(first + open) {
            event_loop.take_askers();
        }
    },
};
