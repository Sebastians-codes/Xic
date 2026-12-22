//! `xic trace`: a trace asked of a running xic, which ends by itself. Alone in
//! its file, since the switches are the whole process's; what is written goes
//! to stderr, so that test runs itself as a child and reads it.

mod client;

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use client::{scratch, screen};
use xic::backend::Event;
use xic::control::Request;
use xic::event_loop::{EventLoop, Input};
use xic::{latency, log};

const CHILD: &str = "XIC_TEST_TRACED_CHILD";

fn ask(server: &mut EventLoop, socket: &Path, seconds: &str, what: &str) {
    let mut stream = UnixStream::connect(socket).unwrap();
    stream.set_read_timeout(Some(client::LIMIT)).unwrap();
    let line = Request::trace(seconds, what).unwrap().line().unwrap();
    stream.write_all(line.as_bytes()).unwrap();
    for _ in 0..3 {
        server.turn(Some(Duration::ZERO)).unwrap();
    }
    let mut said = String::new();
    stream.read_to_string(&mut said).unwrap();
    assert_eq!(said, "ok 0\n");
}

fn after(server: &mut EventLoop, seconds: u64) {
    server.advance(Duration::from_secs(seconds));
    server.turn(Some(Duration::ZERO)).unwrap();
}

/// Runs only in the child.
#[test]
fn child_that_is_asked_for_traces() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let dir = scratch("tr");
    let mut server = screen();
    server.listen(&dir).unwrap();
    let socket = dir.join("xic-wayland-0.sock");

    ask(&mut server, &socket, "20", "frames");
    assert!(log::frame_trace() && !latency::on());
    after(&mut server, 19);
    assert!(log::frame_trace(), "ended early");
    after(&mut server, 1);
    assert!(!log::frame_trace(), "goes on for ever");

    // One in place of another ends that one.
    ask(&mut server, &socket, "20", "frames");
    ask(&mut server, &socket, "5", "latency");
    assert!(latency::on() && !log::frame_trace());
    server.input(Input::Backend(Event::Key {
        code: 173,
        pressed: true,
    }));
    server.turn(Some(Duration::ZERO)).unwrap();
    after(&mut server, 5);
    assert!(!latency::on());

    // What was on from the start stays on.
    log::set_frame_trace(true);
    ask(&mut server, &socket, "1", "frames");
    after(&mut server, 1);
    assert!(log::frame_trace());
}

#[test]
fn a_trace_asked_for_ends_by_itself_and_never_names_a_key() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_that_is_asked_for_traces", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{text}");
    let key = text.lines().find(|l| l.contains(" key "));
    let key = key.unwrap_or_else(|| panic!("no key line in:\n{text}"));
    assert!(key.ends_with(" key 1"), "{key}");
}
