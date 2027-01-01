//! The control socket of a listening xic: `xic dump` and `xic set` over it.

mod client;

use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use client::{LIMIT, Scratch, TestClient, scratch, screen};
use layout::{MonitorId, Point, Size};
use wire::proto::{Iface, wl_compositor};
use xic::backend::Event;
use xic::control::{self, Request};
use xic::desktop::Plug;
use xic::event_loop::{EventLoop, Input};
use xic::record;
use xic::server::Settings;

/// A server, its control socket, and the directory to keep while it runs.
fn listening() -> (EventLoop, PathBuf, Scratch) {
    let dir = scratch("ct");
    let mut server = screen();
    server.listen(&dir).unwrap();
    let socket = dir.join("xic-wayland-0.sock");
    (server, socket, dir)
}

fn connect(socket: &Path) -> UnixStream {
    let stream = UnixStream::connect(socket).unwrap();
    stream.set_nonblocking(true).unwrap();
    stream
}

/// Turns the server until it has closed the connection; what it sent.
fn hear(server: &mut EventLoop, stream: &mut UnixStream) -> Vec<u8> {
    let start = Instant::now();
    let (mut heard, mut bytes) = (Vec::new(), [0; 4096]);
    loop {
        server.turn(Some(Duration::ZERO)).unwrap();
        match stream.read(&mut bytes) {
            Ok(0) => return heard,
            Ok(count) => heard.extend_from_slice(&bytes[..count]),
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => panic!("{e}"),
        }
        assert!(start.elapsed() < LIMIT, "no end: {heard:?}");
    }
}

fn say(server: &mut EventLoop, socket: &Path, line: &str) -> Result<String, String> {
    let mut stream = connect(socket);
    stream.write_all(line.as_bytes()).unwrap();
    control::answer(&hear(server, &mut stream))
}

fn ask(server: &mut EventLoop, socket: &Path, request: &Request) -> Result<String, String> {
    say(server, socket, &request.line().unwrap())
}

fn set(key: &str, value: &str) -> Request {
    Request::Set {
        key: key.into(),
        value: value.into(),
    }
}

/// What `xic dump` says: the version of the one running, then its state.
fn dumped(server: &EventLoop) -> String {
    format!("xic {}\n{}", xic::VERSION, server.dump())
}

#[test]
fn the_dump_comes_over_the_socket() {
    let (mut server, socket, _dir) = listening();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let said = ask(&mut server, &socket, &Request::Dump);
    assert_eq!(said, Ok(dumped(&server)));
}

/// pulse takes the accent of the monitor it is on by this.
#[test]
fn a_window_is_listed_with_its_monitor_and_its_program_s_process() {
    let (mut server, socket, _dir) = listening();
    server.plug_monitor(Plug {
        number: 1,
        connector: "DP-1".to_owned(),
        id: MonitorId::new("a", "second", "one"),
        window: Size { w: 600, h: 300 },
        origin: Point { x: 9000, y: 0 },
        scale: 120,
        refresh: 60_000,
    });
    // The test's own process is not xic's then, but another program's.
    server.be_process(1);
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let shell = c.shell();
    c.roundtrip(&mut server);
    c.open_window(&mut server, shell);
    let listed = |server: &mut EventLoop| ask(server, &socket, &Request::Windows);
    let process = std::process::id();
    let on = |name| {
        Ok(format!(
            "app_id \"\"  title \"\"  on {name}  process {process}  window 1\n"
        ))
    };
    assert_eq!(listed(&mut server), on("nested"));
    // Dragged over to the other one.
    server.input(Input::Backend(Event::Modifiers(0x40)));
    server.input(Input::Backend(Event::Pointer { x: 50, y: 50 }));
    let button = |pressed| Event::Button {
        code: 0x110,
        pressed,
    };
    server.input(Input::Backend(button(true)));
    server.input(Input::Monitor(1, Event::Pointer { x: 300, y: 150 }));
    server.input(Input::Backend(button(false)));
    server.input(Input::Backend(Event::Modifiers(0)));
    assert_eq!(listed(&mut server), on("DP-1"));
}

#[test]
fn a_program_xic_started_itself_is_listed_without_a_process() {
    let (mut server, socket, _dir) = listening();
    // Its connection is a pair of sockets xic made: the kernel names xic.
    let mut c = TestClient::connect_trusted(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let shell = c.shell();
    c.roundtrip(&mut server);
    c.open_window(&mut server, shell);
    let said = ask(&mut server, &socket, &Request::Windows);
    assert_eq!(
        said,
        Ok("app_id \"\"  title \"\"  on nested  window 1\n".to_owned())
    );
}

#[test]
fn a_setting_set_is_in_force_and_listed() {
    let (mut server, socket, _dir) = listening();
    let before = server.desktop().settings();
    assert_eq!(ask(&mut server, &socket, &Request::List), Ok(before));
    assert_eq!(
        ask(&mut server, &socket, &set("gaps", "30")),
        Ok(String::new())
    );
    assert_eq!(server.desktop().layout().config().gaps, 30);
    let list = ask(&mut server, &socket, &Request::List).unwrap();
    assert!(list.lines().any(|l| l.starts_with("gaps 30 ")), "{list}");
}

#[test]
fn what_means_nothing_is_refused_and_changes_nothing() {
    let (mut server, socket, _dir) = listening();
    let before = server.desktop().settings();
    let unknown = ask(&mut server, &socket, &set("colour", "red")).unwrap_err();
    assert!(unknown.contains("unknown setting"), "{unknown}");
    let bad = ask(&mut server, &socket, &set("gaps", "wide")).unwrap_err();
    assert_eq!(bad, "gaps takes pixels, 0 to 256, not \"wide\"");
    for line in ["quit\n", "lock\n", "\n"] {
        assert!(say(&mut server, &socket, line).is_err(), "{line:?}");
    }
    let endless = "set gaps ".to_owned() + &"1".repeat(control::MOST_REQUEST);
    assert!(say(&mut server, &socket, &endless).is_err());
    assert_eq!(server.desktop().settings(), before);
    assert!(!server.desktop().wants_to_quit());
}

#[test]
fn a_request_in_pieces_waits_and_the_silent_keep_nobody_out() {
    let (mut server, socket, _dir) = listening();
    let mut slow = connect(&socket);
    slow.write_all(b"du").unwrap();
    server.turn(Some(Duration::ZERO)).unwrap();
    server.turn(Some(Duration::ZERO)).unwrap();
    assert!(slow.read(&mut [0]).is_err(), "answered or closed early");
    slow.write_all(b"mp\n").unwrap();
    assert_eq!(
        control::answer(&hear(&mut server, &mut slow)),
        Ok(dumped(&server))
    );
    // The oldest of too many makes room.
    let mut silent: Vec<_> = (0..100).map(|_| connect(&socket)).collect();
    assert!(ask(&mut server, &socket, &Request::Dump).is_ok());
    assert_eq!(hear(&mut server, &mut silent[0]), b"");
    // Idle again, nothing wakes the loop.
    drop(silent);
    while server.turn(Some(Duration::ZERO)).unwrap() > 0 {}
    assert_eq!(server.sleep_limit(), None);
}

#[test]
fn many_asking_at_once_are_all_answered() {
    let (mut server, socket, _dir) = listening();
    let mut asking: Vec<_> = (0..100).map(|_| connect(&socket)).collect();
    for stream in &mut asking {
        stream.write_all(b"set\n").unwrap();
    }
    let wanted = Ok(server.desktop().settings());
    for stream in &mut asking {
        assert_eq!(control::answer(&hear(&mut server, stream)), wanted);
    }
}

#[test]
fn a_long_dump_reaches_a_reader_that_is_slow() {
    let (mut server, socket, _dir) = listening();
    let mut clients: Vec<_> = (0..40).map(|_| TestClient::connect(&mut server)).collect();
    for c in &mut clients {
        c.get_registry();
        c.roundtrip(&mut server);
        let compositor = c.bound("wl_compositor");
        for _ in 0..500 {
            let region = c.new_object(Iface::WlRegion);
            c.send(|out| wl_compositor::req::create_region(out, compositor, region));
        }
        c.roundtrip(&mut server);
    }
    let mut stream = connect(&socket);
    stream.write_all(b"dump\n").unwrap();
    // More than a socket holds is on its way before a byte is read.
    for _ in 0..4 {
        server.turn(Some(Duration::ZERO)).unwrap();
    }
    let said = control::answer(&hear(&mut server, &mut stream)).unwrap();
    assert!(said.len() > 300_000, "{}", said.len());
    assert_eq!(said, dumped(&server));
}

#[test]
fn what_a_crashed_xic_left_does_not_stop_the_next() {
    let dir = scratch("ct");
    let socket = dir.join("xic-wayland-0.sock");
    drop(UnixListener::bind(&socket).unwrap());
    let mut server = screen();
    server.listen(&dir).unwrap();
    assert!(ask(&mut server, &socket, &Request::Dump).is_ok());
    let mode = fs::metadata(&socket).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    drop(server);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn each_xic_has_its_own_and_tells_what_it_starts() {
    let dir = scratch("ct");
    let (mut first, mut second) = (screen(), screen());
    first.listen(&dir).unwrap();
    second.listen(&dir).unwrap();
    let mut command = Command::new("true");
    second.child_environment(&mut command);
    let told = command
        .get_envs()
        .find(|(k, _)| *k == OsStr::new("XIC_SOCKET"));
    let socket = dir.join("xic-wayland-1.sock");
    assert_eq!(told.and_then(|(_, v)| v), Some(socket.as_os_str()));
    ask(&mut second, &socket, &set("gaps", "9")).unwrap();
    assert_eq!(second.desktop().layout().config().gaps, 9);
    assert_ne!(first.desktop().layout().config().gaps, 9);
}

#[test]
fn what_it_starts_is_told_nothing_of_the_login_that_started_it() {
    let dir = scratch("ct");
    let mut server = screen();
    server.listen(&dir).unwrap();
    let mut command = Command::new("true");
    server.child_environment(&mut command);
    for name in ["XIC_LIVE", "XIC_READY_MARK", "XIC_LOCK_AT_START"] {
        let told = command.get_envs().find(|(k, _)| *k == OsStr::new(name));
        assert_eq!(told, Some((OsStr::new(name), None)), "{name}");
    }
}

#[test]
fn a_recorded_setting_is_replayed() {
    let dir = scratch("ct");
    let file = dir.join("set.xicrec");
    let mut server = EventLoop::headless(Settings::default());
    server.record_to(&file).unwrap();
    server.listen(&dir).unwrap();
    let socket = dir.join("xic-wayland-0.sock");
    ask(&mut server, &socket, &set("gaps", "17")).unwrap();
    drop(server);
    let replayed = record::replay(&fs::read(file).unwrap(), Settings::default(), None).unwrap();
    assert_eq!(replayed.server.desktop().layout().config().gaps, 17);
}
