//! A start of xic that remembers windows of the one before: every app here is
//! made up.
#![allow(dead_code)] // each test crate uses its own part

use std::ffi::OsStr;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use layout::{Stand, Width};
use wire::proto::{xdg_toplevel, xdg_wm_base};
use xic::backend::Event;
use xic::control::{Request, answer};
use xic::event_loop::{EventLoop, Input};
use xic::reopen::{Session, end, parse, program, write};

use crate::client::{LIMIT, Scratch, Seen, Shell, TestClient, Window, scratch, screen};

pub const WEB: &str = "org.example.web";
pub const TERM: &str = "org.example.term";

/// A window remembered: its app, process, workspace and column.
pub type Was<'a> = (&'a str, u32, usize, usize);

pub struct Run {
    pub server: EventLoop,
    pub dir: Scratch,
    pub clients: Vec<(TestClient, Shell)>,
}

/// The notes are synced and renamed, which takes seconds on a disk that others
/// keep busy: they go where there is none, if there is such a place.
fn in_memory() -> Scratch {
    let memory = Path::new("/dev/shm");
    if memory.is_dir() {
        Scratch::under(memory, "xic-ro")
    } else {
        scratch("ro")
    }
}

pub fn tiled(column: usize) -> Stand {
    Stand::Tiled {
        column,
        row: 0,
        width: Width::User(0.25),
        pinned: false,
        share: None,
    }
}

impl Run {
    /// A start of xic with these remembered, the last of each workspace with
    /// its focus and the first's workspace in front; nothing has run yet.
    pub fn new(windows: &[Was<'_>]) -> Self {
        let run = Run {
            server: screen(),
            dir: in_memory(),
            clients: Vec::new(),
        };
        let names: Vec<String> = {
            let layout = run.server.desktop().layout();
            layout
                .workspaces()
                .iter()
                .map(|w| w.name().into())
                .collect()
        };
        let last = |at: usize| !windows[at + 1..].iter().any(|w| w.2 == windows[at].2);
        let session = Session {
            focus: windows.first().map(|w| names[w.2].clone()),
            windows: (0..windows.len())
                .map(|at| xic::reopen::Window {
                    app: windows[at].0.into(),
                    process: windows[at].1,
                    workspace: names[windows[at].2].clone(),
                    stand: tiled(windows[at].3),
                    fullscreen: false,
                    focused: last(at),
                })
                .collect(),
            ..Session::default()
        };
        let mut text = String::new();
        write(&session, &mut text);
        program(99, b"/bin/sh", &mut text);
        end(&mut text);
        std::fs::write(run.file(), text).unwrap();
        run.entry(WEB, "web --new", "Network");
        run.entry(TERM, "term", "System;TerminalEmulator");
        run
    }

    pub fn file(&self) -> PathBuf {
        self.dir.join("reopen")
    }

    pub fn entry(&self, id: &str, exec: &str, categories: &str) {
        let text = format!(
            "[Desktop Entry]\nType=Application\nName=x\nExec={exec}\nCategories={categories};\n"
        );
        let folder = self.dir.join("applications");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(format!("{id}.desktop")), text).unwrap();
    }

    /// The session begins.
    pub fn begin(&mut self) {
        self.server.listen(&self.dir).unwrap();
        self.server.remember_windows(self.file());
        let folders = vec![self.dir.join("applications")];
        self.server.reopen_windows(folders);
        self.turns();
    }

    pub fn started(windows: &[Was<'_>]) -> Self {
        let mut run = Self::new(windows);
        run.begin();
        run
    }

    /// A few turns, after as many as a beginning waits for the disk.
    pub fn turns(&mut self) {
        let since = Instant::now();
        while self.server.awaits_note() {
            assert!(since.elapsed() < LIMIT, "the note is never read");
            self.server.turn(Some(Duration::ZERO)).unwrap();
        }
        for _ in 0..3 {
            self.server.turn(Some(Duration::ZERO)).unwrap();
        }
    }

    pub fn pass(&mut self, time: Duration) {
        self.server.advance(time);
        self.turns();
    }

    /// What was started, with the start each was told it is.
    pub fn starts(&self) -> Vec<(String, Option<String>)> {
        let said = |c: &Command| {
            let words = c.get_args().skip(3).map(OsStr::to_string_lossy);
            let words: Vec<_> = words.collect();
            (words.join(" "), value(c, "XIC_REOPENED"))
        };
        self.server.spawned().iter().map(said).collect()
    }

    /// A program connects, by this start if one is given.
    pub fn connect(&mut self, start: Option<u32>) -> usize {
        let mut c = TestClient::connect(&mut self.server);
        if let Some(start) = start {
            self.server.input(Input::Started(c.id, start));
        }
        c.get_registry();
        c.roundtrip(&mut self.server);
        let shell = c.shell();
        c.roundtrip(&mut self.server);
        self.clients.push((c, shell));
        self.clients.len() - 1
    }

    pub fn open(&mut self, client: usize, app: &str, parent: Option<Window>) -> Window {
        let (c, shell) = &mut self.clients[client];
        let (shell, server) = (*shell, &mut self.server);
        let window = c.unmapped(shell);
        c.send(|out| {
            if let Some(parent) = parent {
                xdg_toplevel::req::set_parent(out, window.toplevel, Some(parent.toplevel))?;
            }
            xdg_toplevel::req::set_app_id(out, window.toplevel, app)
        });
        c.commit(window.surface);
        c.pump(server);
        c.acknowledge(window.xdg);
        let buffer = c.buffer(shell.graphics);
        c.attach(window.surface, Some(buffer));
        c.commit(window.surface);
        c.roundtrip(server);
        pong(c, shell);
        c.roundtrip(server);
        window
    }

    /// Each window's workspace and column, in the order of the workspaces.
    pub fn places(&self) -> Vec<(usize, usize)> {
        let seats = self.server.desktop().layout().seats();
        let places = seats.filter_map(|(_, seat)| match seat.stand {
            Stand::Tiled { column, .. } => Some((seat.workspace.0, column)),
            _ => None,
        });
        places.collect()
    }

    pub fn in_front(&self) -> usize {
        self.server.desktop().layout().current_workspace().0
    }

    pub fn coming(&self) -> bool {
        self.server.desktop().returning().is_some()
    }

    /// What the note at `file` holds, if it is there and whole.
    pub fn noted(&self, file: &Path) -> Option<Session> {
        parse(&std::fs::read_to_string(file).ok()?).ok()
    }

    pub fn remembered(&self) -> Session {
        self.noted(&self.file()).unwrap()
    }

    /// Turns until `is` holds: files are another thread's.
    pub fn until(&mut self, is: impl Fn(&Self) -> bool) {
        let since = Instant::now();
        while !is(self) {
            assert!(since.elapsed() < LIMIT, "never came to be");
            self.turns();
            std::thread::yield_now();
        }
    }

    /// The same, letting time pass: what found the thread before still busy
    /// is tried again 5 s later.
    pub fn until_later(&mut self, is: impl Fn(&Self) -> bool) {
        let since = Instant::now();
        while !is(self) {
            assert!(since.elapsed() < LIMIT, "never came to be");
            self.pass(Duration::from_secs(5));
            std::thread::yield_now();
        }
    }

    pub fn quit(&mut self) {
        self.server.input(Input::Backend(Event::Closed));
        self.server.run().unwrap();
    }

    /// The next start of xic, in the place of this one, which is gone as it
    /// is: with no more said of its windows.
    pub fn next(&mut self) {
        self.server = screen();
        self.clients.clear();
    }

    /// What `xic` says to a request.
    pub fn ask(&mut self, request: &Request) -> Result<String, String> {
        let mut stream = UnixStream::connect(self.dir.join("xic-wayland-0.sock")).unwrap();
        stream.set_nonblocking(true).unwrap();
        stream
            .write_all(request.line().unwrap().as_bytes())
            .unwrap();
        let (since, mut heard) = (Instant::now(), Vec::new());
        loop {
            assert!(since.elapsed() < LIMIT, "no answer");
            self.server.turn(Some(Duration::ZERO)).unwrap();
            // Fails until the end is there, and keeps what came.
            if stream.read_to_end(&mut heard).is_ok() {
                return answer(&heard);
            }
        }
    }
}

pub fn value(command: &Command, name: &str) -> Option<String> {
    let mut all = command.get_envs();
    let (_, value) = all.find(|(k, _)| *k == OsStr::new(name))?;
    Some(value?.to_string_lossy().into_owned())
}

pub fn pong(c: &mut TestClient, shell: Shell) {
    let pings = c.seen.iter().filter_map(|s| match s {
        Seen::Ping(serial) => Some(*serial),
        _ => None,
    });
    for serial in pings.collect::<Vec<_>>() {
        c.send(|out| xdg_wm_base::req::pong(out, shell.base, serial));
    }
}

pub fn start(command: &str, number: u32) -> (String, Option<String>) {
    (command.to_owned(), Some(number.to_string()))
}
