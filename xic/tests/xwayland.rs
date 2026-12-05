//! X11 through a satellite beside xic: it is run, programs are told its
//! display, and it is run again when it ends. System programs stand in for
//! it; its own file, since it starts processes.

mod client;

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use client::{LIMIT, screen};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

const LOGO: u32 = 0x40;

fn folder(name: &str) -> PathBuf {
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn listening(name: &str) -> (EventLoop, PathBuf) {
    let dir = folder(name);
    let mut server = screen();
    server.listen(&dir).unwrap();
    fs::write(dir.join(".X0-lock"), "1").unwrap();
    (server, dir)
}

fn terminal_environment(server: &mut EventLoop) -> Option<String> {
    server.input(Input::Backend(Event::Modifiers(LOGO)));
    for pressed in [true, false] {
        let code = key::ENTER;
        server.input(Input::Backend(Event::Key { code, pressed }));
    }
    let command = server.spawned().last().expect("a terminal");
    let mut set = command.get_envs();
    let found = set.find(|(name, _)| *name == OsStr::new("DISPLAY"))?;
    found.1.map(|v| v.to_string_lossy().into_owned())
}

#[test]
fn programs_are_told_the_free_display_the_satellite_serves() {
    let (mut server, dir) = listening("x-serve");
    assert_eq!(terminal_environment(&mut server), None, "nothing serves X");
    // Runs until killed, printing its argument. No script of our own: one
    // just written may not be runnable while another test's child holds it.
    server.serve_x11("yes", dir);
    assert_eq!(server.x_display(), Some(1));
    assert_eq!(terminal_environment(&mut server), Some(":1".into()));
}

#[test]
fn a_satellite_that_ends_is_started_again_only_after_a_wait() {
    let (mut server, dir) = listening("x-again");
    server.serve_x11("false", dir);
    assert_eq!(server.x_display(), Some(1));
    // The loop learns that it ended.
    let start = Instant::now();
    while server.x_display().is_some() {
        assert!(start.elapsed() < LIMIT, "its end went unnoticed");
        server.turn(Some(Duration::from_millis(100))).unwrap();
    }
    assert_eq!(server.sleep_limit(), Some(Duration::from_millis(100)));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.x_display(), None, "not before its time");
    server.advance(Duration::from_millis(100));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.x_display(), Some(1));
}

#[test]
fn a_satellite_that_cannot_be_run_leaves_x_unserved_and_the_loop_waiting() {
    let (mut server, dir) = listening("x-missing");
    server.serve_x11("xic-no-such-satellite", dir);
    assert_eq!(server.x_display(), None);
    assert_eq!(server.sleep_limit(), Some(Duration::from_millis(100)));
}
