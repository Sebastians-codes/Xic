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

use client::{LIMIT, TestClient, scratch, screen};
use wire::conn::{Conn, Fill};
use wire::proto::{Iface, wl_callback, wl_display, wl_registry};
use xic::config::{Keep, Privileged, Way};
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

fn program(argv: &[String], keep: Keep) -> &'static Privileged {
    let argv: Vec<&str> = argv.iter().map(|a| &*a.clone().leak()).collect();
    Box::leak(Box::new(Privileged {
        name: "a test program",
        argv: argv.leak(),
        enabled: true,
        keep,
        way: Way::Handed,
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
    let dir = scratch("privileged");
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
    server.run_privileged(program(&argv, Keep::Once));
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

/// The wait before the first new start of a program that ended.
const SOON: Duration = Duration::from_millis(100);

/// Runs `command` until it has ended: how long until it is run again.
fn ended(server: &mut EventLoop, command: &str, keep: Keep) -> Option<Duration> {
    server.run_privileged(program(&[command.to_owned()], keep));
    until(server, "its end went unnoticed", |s| {
        s.privileged_running().count() == 0
    });
    server.sleep_limit()
}

/// A screen somebody locked and then left: covered, with nobody holding it.
fn abandoned() -> EventLoop {
    let mut server = screen();
    let mut locker = TestClient::connect_trusted(&mut server);
    locker.get_registry();
    locker.roundtrip(&mut server);
    let manager = locker.bound("ext_session_lock_manager_v1");
    locker.lock(manager);
    locker.roundtrip(&mut server);
    drop(locker);
    // Another test's fork may hold the socket open for a moment.
    until(&mut server, "still held", |s| {
        s.server().shared.lock.holder().is_none()
    });
    assert!(server.server().locked());
    server
}

fn started_after_the_first_wait(server: &mut EventLoop) -> usize {
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.privileged_running().count(), 0, "not yet");
    server.advance(SOON);
    server.turn(Some(Duration::ZERO)).unwrap();
    server.privileged_running().count()
}

#[test]
fn a_long_running_program_is_started_again_after_a_wait_however_it_ended() {
    for command in ["true", "false"] {
        let mut server = screen();
        let wait = ended(&mut server, command, Keep::Running);
        assert_eq!(wait, Some(SOON), "{command}");
        assert_eq!(started_after_the_first_wait(&mut server), 1);
    }
}

/// As when a bar crashes: its socket is used up, so it gets a new one.
#[test]
fn a_long_running_program_that_is_killed_is_soon_back_on_a_new_connection() {
    let dir = scratch("killed");
    let starts = dir.join("starts");
    let script = format!("echo $$ >>{}; exec sleep 600", starts.display());
    let argv = ["sh".to_owned(), "-c".to_owned(), script];
    let bar = program(&argv, Keep::Running);
    let mut server = screen();
    server.run_privileged(bar);
    until(&mut server, "it never started", |_| started(&starts) == 1);
    let first = server.server().clients().next().expect("connected").0;
    let pid = fs::read_to_string(&starts).unwrap();
    let kill = Command::new("kill").args(["-KILL", pid.trim()]).status();
    assert!(kill.unwrap().success());
    until(&mut server, "its end went unnoticed", |s| {
        s.privileged_running().count() == 0 && s.server().clients().count() == 0
    });
    assert_eq!(server.sleep_limit(), Some(SOON));
    assert_eq!(started_after_the_first_wait(&mut server), 1);
    until(&mut server, "not run again", |_| started(&starts) == 2);
    let second = server.server().clients().next().expect("connected").0;
    assert_ne!(first, second);
}

#[test]
fn a_program_run_once_is_never_started_again_even_when_it_failed() {
    for command in ["true", "false", "xic-no-such-program"] {
        let mut server = screen();
        assert_eq!(ended(&mut server, command, Keep::Once), None, "{command}");
    }
}

#[test]
fn a_locker_that_ends_while_the_screen_is_locked_is_started_again() {
    for command in ["true", "false"] {
        let mut server = abandoned();
        let wait = ended(&mut server, command, Keep::WhileLocked);
        assert_eq!(wait, Some(SOON), "{command}");
        assert_eq!(started_after_the_first_wait(&mut server), 1);
    }
}

#[test]
fn a_locker_that_ends_with_the_screen_unlocked_is_left_alone() {
    for command in ["true", "false"] {
        let mut server = screen();
        let wait = ended(&mut server, command, Keep::WhileLocked);
        assert_eq!(wait, None, "{command}");
    }
}

#[test]
fn a_locker_that_keeps_dying_is_given_up_until_asked_for_again() {
    let mut server = abandoned();
    let locker = program(&["false".to_owned()], Keep::WhileLocked);
    server.run_privileged(locker);
    let mut starts = 1;
    loop {
        until(&mut server, "its end went unnoticed", |s| {
            s.privileged_running().count() == 0
        });
        let Some(wait) = server.sleep_limit() else {
            break;
        };
        assert!(starts < 20, "never given up");
        server.advance(wait);
        server.turn(Some(Duration::ZERO)).unwrap();
        starts += 1;
    }
    assert_eq!(starts, 9);
    server.run_privileged(locker);
    until(&mut server, "its end went unnoticed", |s| {
        s.privileged_running().count() == 0
    });
    assert_eq!(server.sleep_limit(), Some(SOON));
}

#[test]
fn a_session_program_is_told_the_x_display() {
    let dir = scratch("session");
    let out = dir.join("display");
    let mut server = screen();
    server.listen(&dir).unwrap();
    let script = format!(
        "echo \"$DISPLAY\" >{0}.part && mv {0}.part {0}",
        out.display()
    );
    let argv = ["sh".to_owned(), "-c".to_owned(), script];
    let programs = std::slice::from_ref(program(&argv, Keep::Once));
    // `yes` stands in for the satellite: it runs until it is ended.
    server.start_session(programs, Some(("yes", dir.to_path_buf())));
    let display = server.x_display().expect("X11 served");
    until(&mut server, "no report", |_| out.exists());
    assert_eq!(fs::read_to_string(&out).unwrap(), format!(":{display}\n"));
}

/// A stand-in locker that notes each start in `starts`, then keeps running,
/// with its connection dropped if `deaf`.
fn lingering(starts: &std::path::Path, deaf: bool) -> &'static Privileged {
    let drop = match deaf {
        true => "exec {WAYLAND_SOCKET}>&-; ",
        false => "",
    };
    let script = format!("echo x >>{}; {drop}exec sleep 600", starts.display());
    let argv = ["bash".to_owned(), "-c".to_owned(), script];
    program(&argv, Keep::WhileLocked)
}

fn started(starts: &std::path::Path) -> usize {
    fs::read_to_string(starts).map_or(0, |s| s.lines().count())
}

#[test]
fn a_locker_that_drops_its_connection_while_locked_is_killed_and_started_again() {
    let dir = scratch("deaf");
    let starts = dir.join("starts");
    let mut server = abandoned();
    server.run_privileged(lingering(&starts, true));
    until(&mut server, "it was left running", |s| {
        s.privileged_running().count() == 0
    });
    assert_eq!(server.sleep_limit(), Some(SOON));
    server.advance(SOON);
    server.turn(Some(Duration::ZERO)).unwrap();
    assert_eq!(server.privileged_running().count(), 1);
}

#[test]
fn asking_replaces_a_locker_that_dropped_its_connection_and_no_other() {
    for deaf in [true, false] {
        let dir = scratch(&format!("ask-{deaf}"));
        let starts = dir.join("starts");
        let mut server = screen();
        let locker = lingering(&starts, deaf);
        server.run_privileged(locker);
        until(&mut server, "it never started", |s| {
            started(&starts) == 1 && s.server().clients().count() == usize::from(!deaf)
        });
        // Nothing is locked: it is left alone until asked for.
        assert_eq!(server.privileged_running().count(), 1);
        server.run_privileged(locker);
        if deaf {
            until(&mut server, "not replaced", |_| started(&starts) == 2);
        } else {
            server.turn(Some(Duration::ZERO)).unwrap();
            assert_eq!(server.server().clients().count(), 1, "a second beside it");
        }
        assert_eq!(server.privileged_running().count(), 1);
    }
}

#[test]
fn ending_a_program_never_waits_for_it_on_the_spot() {
    let dir = scratch("stubborn");
    let starts = dir.join("starts");
    let script = format!(
        "trap '' TERM; echo x >>{}; exec {{WAYLAND_SOCKET}}>&-; exec sleep 600",
        starts.display()
    );
    let argv = ["bash".to_owned(), "-c".to_owned(), script];
    let locker = program(&argv, Keep::WhileLocked);
    let mut server = screen();
    server.run_privileged(locker);
    until(&mut server, "it kept its connection", |s| {
        started(&starts) == 1 && s.server().clients().count() == 0
    });
    server.run_privileged(locker);
    // Killed and left for the loop to collect once it is gone.
    assert_eq!(server.leaving().count(), 1);
    until(&mut server, "never collected", |s| s.leaving().count() == 0);
}

/// The client the server takes for whoever connects to `path` now.
fn arrive(server: &mut EventLoop, path: &std::path::Path) -> TestClient {
    let before: Vec<_> = server.server().clients().map(|c| c.0).collect();
    let socket = UnixStream::connect(path).unwrap();
    until(server, "not taken", |s| {
        s.server().clients().count() > before.len()
    });
    let id = {
        let mut clients = server.server().clients().map(|c| c.0);
        clients.find(|id| !before.contains(id)).unwrap()
    };
    let mut c = TestClient::over(socket, id);
    c.get_registry();
    c.roundtrip(server);
    c
}

/// The screen-share portal is told of a socket of its own, so that what it
/// starts reaches it too; xic's public socket stays as untrusted as ever.
#[test]
fn the_portal_and_what_it_starts_may_capture_the_screen_and_nothing_more() {
    let dir = scratch("portal-start");
    let out = dir.join("display");
    let mut server = screen();
    let name = server.listen(&dir).unwrap().to_owned();
    let script = format!(
        "echo \"$WAYLAND_DISPLAY ${{WAYLAND_SOCKET:-none}}\" >{0}.part && mv {0}.part {0}",
        out.display()
    );
    let argv: Vec<&str> = ["sh", "-c", &script]
        .iter()
        .map(|a| &*a.to_string().leak())
        .collect();
    let portal = Box::leak(Box::new(Privileged {
        name: "a test portal",
        argv: argv.leak(),
        enabled: true,
        keep: Keep::Once,
        way: Way::Listening,
    }));
    server.run_privileged(portal);
    until(&mut server, "it said nothing", |_| out.exists());
    let said = fs::read_to_string(&out).unwrap();
    let (display, socket) = said.trim().split_once(' ').unwrap();
    assert_eq!(socket, "none");
    let theirs = arrive(&mut server, std::path::Path::new(display));
    let public = arrive(&mut server, &dir.join(name));
    let capture = [
        "ext_image_copy_capture_manager_v1",
        "ext_output_image_capture_source_manager_v1",
        "zwlr_layer_shell_v1",
    ];
    for global in capture {
        assert!(theirs.global(global).is_some(), "{global}");
        assert!(public.global(global).is_none(), "{global}");
    }
    for global in [
        "ext_session_lock_manager_v1",
        "zwlr_output_manager_v1",
        "xic_shell_v1",
    ] {
        assert!(theirs.global(global).is_none(), "{global}");
    }
}
