//! `xic copies` as xic starts it: the binary with a trusted connection to a
//! headless xic, and this test in the place of the program that shows what it
//! keeps. Alone in its file, since a started process shares the test's sockets
//! until it is running.

mod client;

use std::io::{Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::{Duration, Instant};

use client::{Seen, TestClient, scratch, screen};
use wire::proto::ext_data_control_source_v1 as source;
use wire::proto::{
    Iface, ext_data_control_device_v1 as device, ext_data_control_manager_v1 as manager,
    wl_data_offer,
};
use xic::backend::child::Child;
use xic::backend::poll::never_wait;
use xic::backend::{copies, trusted};
use xic::event_loop::{EventLoop, Input};

/// Turns the server until `done`.
fn until(server: &mut EventLoop, what: &str, mut done: impl FnMut(&mut EventLoop) -> bool) {
    let start = Instant::now();
    while !done(server) {
        server.turn(Some(Duration::from_millis(1))).unwrap();
        assert!(start.elapsed() < Duration::from_secs(5), "{what}");
    }
}

fn keeper(server: &mut EventLoop, folder: &Path, asker: &Path) -> Child {
    let argv = [env!("CARGO_BIN_EXE_xic"), "copies"];
    let (child, socket) = trusted::start(&argv, |command| {
        command
            .env("XDG_RUNTIME_DIR", folder)
            .env("WAYLAND_DISPLAY", "test")
            .env("XIC_COPIES", asker);
    })
    .unwrap();
    server.connect_trusted(socket).unwrap();
    child
}

/// A program that copies without a window.
struct Tool {
    c: TestClient,
    manager: u32,
    device: u32,
}

impl Tool {
    fn new(server: &mut EventLoop) -> Self {
        let mut c = TestClient::connect_trusted(server);
        c.get_registry();
        c.roundtrip(server);
        let (manager, seat) = (c.bound("ext_data_control_manager_v1"), c.bound("wl_seat"));
        let device = c.new_object(Iface::ExtDataControlDeviceV1);
        c.send(|out| manager::req::get_data_device(out, manager, device, seat));
        c.roundtrip(server);
        Tool { c, manager, device }
    }

    /// Copies something that can be had in `kinds`.
    fn copy(&mut self, server: &mut EventLoop, kinds: &[&str]) {
        let (id, manager, device) = (
            self.c.new_object(Iface::ExtDataControlSourceV1),
            self.manager,
            self.device,
        );
        self.c.send(|out| {
            manager::req::create_data_source(out, manager, id)?;
            for kind in kinds {
                source::req::offer(out, id, kind)?;
            }
            device::req::set_selection(out, device, Some(id))
        });
        self.c.roundtrip(server);
    }

    /// Hands `bytes` to whoever asks for what was copied.
    fn hand_over(&mut self, server: &mut EventLoop, bytes: &[u8]) {
        until(server, "nobody asked for it", |server| {
            self.c.roundtrip(server);
            !self.c.fds.is_empty()
        });
        let mut into = std::fs::File::from(self.c.fds.remove(0));
        into.write_all(bytes).unwrap();
    }
}

/// What shows the copies.
struct Asker {
    stream: UnixStream,
    heard: Vec<u8>,
}

impl Asker {
    fn new(folder: &Path) -> Self {
        let stream = UnixStream::connect(copies::path(folder, "test")).unwrap();
        never_wait(stream.as_fd()).unwrap();
        let heard = Vec::new();
        Asker { stream, heard }
    }

    fn ask(&mut self, what: &[u8]) {
        self.stream.write_all(what).unwrap();
    }

    /// Takes off all that is heard until it ends with `end`.
    fn hears(&mut self, server: &mut EventLoop, end: &str) -> String {
        until(server, end, |_| {
            let _ = self.stream.read_to_end(&mut self.heard);
            self.heard.ends_with(end.as_bytes())
        });
        String::from_utf8_lossy(&std::mem::take(&mut self.heard)).into_owned()
    }
}

/// What an app with the focus gets when it pastes.
fn paste(server: &mut EventLoop, app: &mut TestClient, kind: &str) -> Vec<u8> {
    app.roundtrip(server);
    let offered = app.seen.iter().rev().find_map(|e| match e {
        Seen::Selection(offer) => Some(*offer),
        _ => None,
    });
    let offer = offered.flatten().expect("something is copied");
    let (mut reader, writer) = std::io::pipe().unwrap();
    app.send(|out| wl_data_offer::req::receive(out, offer, kind, writer.into()));
    app.pump(server);
    never_wait(reader.as_fd()).unwrap();
    let mut pasted = Vec::new();
    until(server, "nothing pasted", |_| {
        reader.read_to_end(&mut pasted).is_ok()
    });
    pasted
}

#[test]
fn copies_are_remembered_told_of_and_put_back_and_a_password_is_not() {
    let folder = scratch("copies");
    let mut server = screen();
    let server = &mut server;
    let mut app = TestClient::connect(server);
    app.get_registry();
    app.roundtrip(server);
    let shell = app.shell();
    app.clipboard(shell);
    app.open_window(server, shell);
    let mut keeper = keeper(server, &folder, &std::env::current_exe().unwrap());
    let socket = copies::path(&folder, "test");
    until(server, "no socket", |_| socket.exists());

    let mut asker = Asker::new(&folder);
    asker.ask(b"follow\n");
    assert_eq!(asker.hears(server, "all\n"), "rules 500 0\nnow 0\nall\n");

    let mut tool = Tool::new(server);
    tool.copy(server, &["text/plain;charset=utf-8", "text/other"]);
    tool.hand_over(server, b"words");
    let heard = asker.hears(server, "now 1\n");
    let (line, after) = heard.split_once('\n').unwrap();
    let line: Vec<&str> = line.split(' ').collect();
    assert_eq!(line[..3], ["copy", "1", "text"]);
    assert_eq!(line[4..], ["5", "0", "0", "5"]);
    assert_eq!(after, "wordsnow 1\n");

    // A password is on the clipboard, and nowhere else.
    tool.copy(server, &["text/plain", "x-kde-passwordManagerHint"]);
    assert_eq!(asker.hears(server, "now 0\n"), "now 0\n");
    tool.c.roundtrip(server);
    assert!(tool.c.fds.is_empty(), "nobody asked for it");

    // The first is put back: whoever pastes gets it from the keeper.
    asker.ask(b"take 1\n");
    let heard = asker.hears(server, "taken 1\n");
    assert!(heard.ends_with("wordsnow 1\ntaken 1\n"), "{heard}");
    for kind in ["text/plain", "UTF8_STRING"] {
        assert_eq!(paste(server, &mut app, kind), b"words");
    }

    asker.ask(b"put image/png 4\nabcd");
    let heard = asker.hears(server, "taken 2\n");
    assert!(heard.starts_with("copy 2 picture "), "{heard}");
    assert_eq!(paste(server, &mut app, "image/png"), b"abcd");
    asker.ask(b"whole 2\nwhole 9\nforget 2\n");
    let heard = asker.hears(server, "now 0\n");
    assert_eq!(heard, "whole 2 4\nabcdlost 9\ngone 2\nnow 0\n");

    // Whoever comes later is told of what there is.
    let mut later = Asker::new(&folder);
    later.ask(b"follow\n");
    assert!(later.hears(server, "all\n").starts_with("copy 1 text "));

    // Its program closes: it can be pasted still.
    tool.copy(server, &["text/plain"]);
    tool.hand_over(server, b"left behind");
    let heard = asker.hears(server, "now 3\n");
    assert!(heard.ends_with("left behindnow 3\n"), "{heard}");
    app.roundtrip(server);
    app.seen.clear();
    drop(tool);
    until(server, "nobody offers it", |server| {
        app.roundtrip(server);
        let there = |e: &Seen| matches!(e, Seen::Selection(Some(_)));
        app.seen.iter().any(there)
    });
    assert_eq!(paste(server, &mut app, "text/plain"), b"left behind");
    later.hears(server, "now 3\n");

    // Emptied on purpose it stays empty.
    let mut tool = Tool::new(server);
    tool.copy(server, &["text/plain"]);
    tool.hand_over(server, b"wiped");
    asker.hears(server, "now 4\n");
    later.hears(server, "now 4\n");
    let device = tool.device;
    tool.c
        .send(|out| device::req::set_selection(out, device, None));
    tool.c.roundtrip(server);
    assert_eq!(asker.hears(server, "now 0\n"), "now 0\n");
    drop(tool);
    app.roundtrip(server);
    app.roundtrip(server);
    let last = app
        .seen
        .iter()
        .rev()
        .find(|e| matches!(e, Seen::Selection(_)));
    assert_eq!(last, Some(&Seen::Selection(None)));
    asker.ask(b"forget 4\n");
    assert_eq!(asker.hears(server, "gone 4\n"), "gone 4\n");

    // One that says what nobody understands is let go of, and only it.
    later.ask(b"give me everything\n");
    until(server, "still listened to", |_| {
        let mut rest = [0; 64];
        matches!(later.stream.read(&mut rest), Ok(0))
    });

    // The user wants fewer kept, and then none: that goes for what is there.
    let set = |server: &mut EventLoop, key: &str, value: &str| {
        let (key, value) = (key.to_owned(), value.to_owned());
        server.input(Input::Set { key, value });
    };
    set(server, "copies-last", "1h");
    assert_eq!(asker.hears(server, "rules 500 3600\n"), "rules 500 3600\n");
    asker.ask(b"forget 1\n");
    assert_eq!(asker.hears(server, "gone 1\n"), "gone 1\n");
    set(server, "copies", "off");
    let heard = asker.hears(server, "rules 0 3600\n");
    assert_eq!(heard, "gone 3\nrules 0 3600\n");
    let mut tool = Tool::new(server);
    tool.copy(server, &["text/plain"]);
    tool.c.roundtrip(server);
    assert!(tool.c.fds.is_empty(), "nobody asked for it");
    assert!(!keeper.has_ended());
}

#[test]
fn any_other_program_is_told_nothing_and_the_socket_goes_with_xic() {
    let folder = scratch("copies-other");
    let mut server = screen();
    let mut keeper = keeper(&mut server, &folder, Path::new("/nowhere"));
    let socket = copies::path(&folder, "test");
    until(&mut server, "no socket", |_| socket.exists());
    let mut asker = Asker::new(&folder);
    let _ = asker.stream.write_all(b"follow\n");
    until(&mut server, "it is listened to", |_| {
        let mut heard = [0; 64];
        match asker.stream.read(&mut heard) {
            Ok(told) => {
                assert_eq!(told, 0);
                true
            }
            Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
        }
    });
    drop(server);
    let start = Instant::now();
    while !keeper.has_ended() {
        assert!(start.elapsed() < Duration::from_secs(5), "it stays");
        std::thread::yield_now();
    }
    assert!(!socket.exists());
}
