//! The listening socket: a real client connects to it by name.

mod client;

use std::fs;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};

use client::{TestClient, settle};
use xic::event_loop::EventLoop;
use xic::server::Settings;

/// An empty runtime directory of this test's own.
fn runtime_dir() -> PathBuf {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    // Short: socket paths have about a hundred bytes.
    let dir =
        PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("rt{n}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn listening(dir: &std::path::Path) -> (EventLoop, String) {
    let mut server = EventLoop::headless(Settings::default());
    let name = server.listen(dir).unwrap().to_owned();
    (server, name)
}

#[test]
fn a_client_connects_through_the_socket() {
    let dir = runtime_dir();
    let (mut server, name) = listening(&dir);
    assert_eq!(name, "wayland-0");
    let socket = UnixStream::connect(dir.join(&name)).unwrap();
    settle(&mut server);
    let (id, _) = server.server().clients().next().expect("accepted");
    let mut client = TestClient::over(socket, id);
    client.get_registry();
    client.roundtrip(&mut server);
    assert!(client.global("wl_compositor").is_some());
}

#[test]
fn a_second_server_takes_the_next_name() {
    let dir = runtime_dir();
    let (_first, a) = listening(&dir);
    let (_second, b) = listening(&dir);
    assert_eq!((a.as_str(), b.as_str()), ("wayland-0", "wayland-1"));
}

#[test]
fn a_socket_nobody_holds_is_taken_over() {
    let dir = runtime_dir();
    drop(UnixListener::bind(dir.join("wayland-0")).unwrap());
    let (_server, name) = listening(&dir);
    assert_eq!(name, "wayland-0");
    UnixStream::connect(dir.join(name)).unwrap();
}

#[test]
fn socket_and_lock_go_with_the_server() {
    let dir = runtime_dir();
    drop(listening(&dir));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn a_missing_directory_is_an_error() {
    let mut server = EventLoop::headless(Settings::default());
    assert!(server.listen(&runtime_dir().join("absent")).is_err());
}

#[test]
fn children_are_told_the_display() {
    let dir = runtime_dir();
    let (server, name) = listening(&dir);
    let mut command = Command::new("env");
    server.child_environment(&mut command);
    let output = command.stdout(Stdio::piped()).output().unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    let line = format!("WAYLAND_DISPLAY={name}");
    assert!(text.lines().any(|l| l == line), "{text}");
}
