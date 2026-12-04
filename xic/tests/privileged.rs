//! The programs xic starts itself get the privileged globals, on a socket
//! made for each; nobody else does. This test binary plays such a program,
//! and so has a file of its own: it starts processes.

mod client;

use std::fs;
use std::io::Write;
use std::os::fd::{FromRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use client::{LIMIT, screen};
use wire::conn::{Conn, Fill};
use wire::proto::{Iface, wl_callback, wl_display, wl_registry};
use xic::config::Privileged;
use xic::event_loop::EventLoop;
use xic::handlers;
use xic::server::{Global, Settings};

const OUT: &str = "XIC_PRIVILEGED_OUT";
const PUBLIC: &str = "XIC_PRIVILEGED_PUBLIC";

/// A global only the trusted see; it exists in this test.
const GATED: &[Global] = &[Global {
    iface: Iface::WlFixes,
    version: 1,
    privileged: true,
    enabled: true,
    bind: handlers::wl_fixes::bind,
}];

/// Whether the registry on `socket` shows the gated global.
fn shows(socket: UnixStream) -> bool {
    socket.set_nonblocking(false).unwrap();
    let mut conn = Conn::new(socket, 4096).unwrap();
    conn.send(|out| {
        wl_display::req::get_registry(out, 1, 2)?;
        wl_display::req::sync(out, 1, 3)
    })
    .unwrap();
    let start = Instant::now();
    let mut found = false;
    loop {
        assert!(start.elapsed() < LIMIT, "no answer");
        let _ = conn.flush();
        let filled = conn.fill().unwrap();
        while let Some(mut message) = conn.next_message().unwrap() {
            if message.object == 2 {
                let event = wl_registry::Event::parse(message.opcode, &mut message.args);
                if let Ok(wl_registry::Event::Global { interface, .. }) = event {
                    found |= interface == "wl_fixes";
                }
            } else if message.object == 3 {
                wl_callback::Event::parse(message.opcode, &mut message.args).unwrap();
                return found;
            }
        }
        assert_ne!(filled, Fill::Closed, "hung up");
        std::thread::yield_now();
    }
}

/// What the program does when xic runs it: reports what it was given. A
/// plain test run, without `OUT`, does nothing.
#[test]
fn as_a_privileged_program() {
    let Some(out) = std::env::var_os(OUT) else {
        return;
    };
    let fd: RawFd = std::env::var("WAYLAND_SOCKET").unwrap().parse().unwrap();
    // SAFETY: the descriptor xic left open for us, owned by nothing else.
    let socket = unsafe { UnixStream::from_raw_fd(fd) };
    // As libwayland does: nothing we start gets it.
    // SAFETY: changes one flag of our own descriptor.
    unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) };
    let own = shows(socket);
    // What it starts finds xic by name, on the public socket.
    let name = std::env::var("WAYLAND_DISPLAY").ok();
    let public = name
        .as_ref()
        .zip(std::env::var_os(PUBLIC))
        .map(|(name, dir)| shows(UnixStream::connect(PathBuf::from(dir).join(name)).unwrap()));
    // And what a program it starts finds open.
    let listing = Command::new("ls")
        .args(["-l", "/proc/self/fd"])
        .output()
        .unwrap();
    let sockets = String::from_utf8_lossy(&listing.stdout)
        .matches("socket:")
        .count();
    let report = format!("own {own} public {public:?} inherited {sockets} display {name:?}\n");
    let part = PathBuf::from(&out).with_extension("part");
    fs::File::create(&part)
        .unwrap()
        .write_all(report.as_bytes())
        .unwrap();
    fs::rename(part, out).unwrap();
}

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let dir = dir.join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn program(argv: &[String], keep_running: bool) -> &'static Privileged {
    let argv: Vec<&str> = argv.iter().map(|a| &*a.clone().leak()).collect();
    Box::leak(Box::new(Privileged {
        name: "a test program",
        argv: argv.leak(),
        enabled: true,
        keep_running,
    }))
}

fn until(server: &mut EventLoop, what: &str, mut done: impl FnMut(&EventLoop) -> bool) {
    let start = Instant::now();
    while !done(server) {
        assert!(start.elapsed() < LIMIT, "{what}");
        server.turn(Some(Duration::from_millis(10))).unwrap();
    }
}

#[test]
fn a_program_xic_starts_sees_privileged_globals_and_nothing_else_does() {
    let dir = folder("privileged");
    let out = dir.join("report");
    let mut server = EventLoop::headless(Settings {
        globals: GATED,
        ..Settings::default()
    });
    let name = server.listen(&dir).unwrap().to_owned();
    let exe = std::env::current_exe().unwrap();
    let argv = [
        "env".to_owned(),
        format!("{OUT}={}", out.display()),
        format!("{PUBLIC}={}", dir.display()),
        exe.display().to_string(),
        "--exact".to_owned(),
        "as_a_privileged_program".to_owned(),
    ];
    server.run_privileged(program(&argv, false));
    // A program started beside it finds none of its socket.
    let listing = Command::new("ls")
        .args(["-l", "/proc/self/fd"])
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&listing.stdout).contains("socket:"));
    until(&mut server, "no report", |_| out.exists());
    let report = format!("own true public Some(false) inherited 0 display Some({name:?})\n");
    assert_eq!(fs::read_to_string(&out).unwrap(), report);
    until(&mut server, "it never ended", |s| {
        s.privileged_running().count() == 0
    });
    assert_eq!(server.sleep_limit(), None, "run once: not again");
}

/// Runs `command` until it has ended: how long until it is run again.
fn ended(command: &str, keep_running: bool) -> (EventLoop, Option<Duration>) {
    let mut server = screen();
    server.run_privileged(program(&[command.to_owned()], keep_running));
    until(&mut server, "its end went unnoticed", |s| {
        s.privileged_running().count() == 0
    });
    let wait = server.sleep_limit();
    (server, wait)
}

#[test]
fn a_long_running_program_is_started_again_after_a_wait_however_it_ended() {
    for command in ["true", "false"] {
        let (mut server, wait) = ended(command, true);
        assert_eq!(wait, Some(Duration::from_secs(1)), "{command}");
        server.turn(Some(Duration::ZERO)).unwrap();
        assert_eq!(server.privileged_running().count(), 0, "not yet");
        server.advance(Duration::from_secs(1));
        server.turn(Some(Duration::ZERO)).unwrap();
        assert_eq!(server.privileged_running().count(), 1);
    }
}

#[test]
fn a_program_run_once_is_never_started_again_even_when_it_failed() {
    for command in ["true", "false", "xic-no-such-program"] {
        let mut server = screen();
        server.run_privileged(program(&[command.to_owned()], false));
        until(&mut server, "its end went unnoticed", |s| {
            s.privileged_running().count() == 0
        });
        assert_eq!(server.sleep_limit(), None, "{command}");
    }
}
