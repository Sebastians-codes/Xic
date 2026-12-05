//! X11 through a satellite beside xic: it is run, programs are told its
//! display, and it is run again when it ends. System programs stand in for
//! it; its own file, since it starts processes.

mod client;

use std::ffi::OsStr;
use std::fs;
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use client::{LIMIT, Scratch, scratch, screen};
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::input::bindings::key;

const LOGO: u32 = 0x40;

fn listening(name: &str) -> (EventLoop, Scratch) {
    let dir = scratch(name);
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
    server.serve_x11("yes", dir.to_path_buf());
    assert_eq!(server.x_display(), Some(1));
    assert_eq!(terminal_environment(&mut server), Some(":1".into()));
}

/// Turns the loop until the satellite's end has been noticed: a new start is
/// then what it waits for.
fn until_it_ended(server: &mut EventLoop) {
    let start = Instant::now();
    while server.sleep_limit().is_none() {
        assert!(start.elapsed() < LIMIT, "its end went unnoticed");
        server.turn(Some(Duration::from_millis(100))).unwrap();
    }
}

#[test]
fn a_satellite_that_ends_is_started_again_after_a_wait_on_the_same_display() {
    let (mut server, dir) = listening("x-again");
    server.serve_x11("false", dir.to_path_buf());
    assert_eq!(server.x_display(), Some(1));
    until_it_ended(&mut server);
    assert_eq!(server.sleep_limit(), Some(Duration::from_millis(100)));
    // Meanwhile the display stays ours: programs are told of it, and one that
    // connects waits for the next satellite.
    assert_eq!(terminal_environment(&mut server), Some(":1".into()));
    UnixStream::connect(dir.join(".X11-unix/X1")).expect("held while down");
    assert!(dir.join(".X1-lock").exists());
    server.advance(Duration::from_millis(100));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.x_display(), Some(1));
}

#[test]
fn a_satellite_given_up_lets_its_display_go() {
    let (mut server, dir) = listening("x-given-up");
    server.serve_x11("false", dir.to_path_buf());
    let start = Instant::now();
    while server.x_display().is_some() {
        assert!(start.elapsed() < LIMIT, "never given up");
        server.advance(Duration::from_secs(1));
        server.turn(Some(Duration::from_millis(1))).unwrap();
    }
    assert!(UnixStream::connect(dir.join(".X11-unix/X1")).is_err());
    assert!(!dir.join(".X1-lock").exists());
}

#[test]
fn a_satellite_that_cannot_be_run_is_tried_again_on_the_display_held_for_it() {
    let (mut server, dir) = listening("x-not-yet");
    // A folder in its place: there, but nothing to run.
    let program = dir.join("satellite");
    fs::create_dir(&program).unwrap();
    server.serve_x11(program.to_str().unwrap(), dir.to_path_buf());
    assert_eq!(server.x_display(), Some(1));
    assert_eq!(server.sleep_limit(), Some(Duration::from_millis(100)));
    assert_eq!(terminal_environment(&mut server), Some(":1".into()));
    UnixStream::connect(dir.join(".X11-unix/X1")).expect("held meanwhile");
    // A lower number coming free changes nothing; the program turns up.
    fs::remove_file(dir.join(".X0-lock")).unwrap();
    fs::remove_dir(&program).unwrap();
    std::os::unix::fs::symlink("/usr/bin/yes", &program).unwrap();
    server.advance(Duration::from_millis(100));
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.x_display(), Some(1));
    assert_eq!(server.sleep_limit(), None, "it runs");
}

#[test]
fn a_satellite_that_can_never_be_run_is_given_up_and_the_display_let_go() {
    let (mut server, dir) = listening("x-never");
    let program = dir.join("satellite");
    fs::create_dir(&program).unwrap();
    server.serve_x11(program.to_str().unwrap(), dir.to_path_buf());
    // Each wait, longer than the last, and then no more.
    let mut tries = 0;
    while let Some(wait) = server.sleep_limit() {
        assert_eq!(server.x_display(), Some(1));
        server.advance(wait);
        server.turn(Some(Duration::ZERO)).unwrap();
        tries += 1;
        assert!(tries <= 8, "never given up");
    }
    assert_eq!((tries, server.x_display()), (8, None));
    assert!(UnixStream::connect(dir.join(".X11-unix/X1")).is_err());
    assert!(!dir.join(".X1-lock").exists());
}

#[test]
fn a_satellite_that_is_not_installed_is_given_up_at_once() {
    let (mut server, dir) = listening("x-missing");
    server.serve_x11("xic-no-such-satellite", dir.to_path_buf());
    assert_eq!((server.x_display(), server.sleep_limit()), (None, None));
    assert!(UnixStream::connect(dir.join(".X11-unix/X1")).is_err());
    assert!(!dir.join(".X1-lock").exists());
}
