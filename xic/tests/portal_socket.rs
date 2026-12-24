//! Who may come to the socket made for the screen-share portal: the portal
//! and what it starts, as `slurp` and `grim`. This test binary plays them
//! all, and so has a file of its own: it starts processes.

mod client;

use std::fs;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use client::{LIMIT, scratch, screen};
use wire::conn::{Conn, Fill};
use wire::proto::{wl_callback, wl_display, wl_registry};
use xic::config::{Keep, Privileged, Way};
use xic::event_loop::EventLoop;

/// Where the program played says what it saw; what it starts says so in the
/// file of that name and `.child`.
const OUT: &str = "XIC_PORTAL_OUT";

/// The globals there are on `socket`; `None` if nobody listens to us.
fn globals(socket: UnixStream) -> Option<Vec<String>> {
    socket.set_nonblocking(false).unwrap();
    let mut conn = Conn::new(socket, 4096).ok()?;
    conn.send(|out| {
        wl_display::req::get_registry(out, 1, 2)?;
        wl_display::req::sync(out, 1, 3)
    })
    .ok()?;
    let (start, mut found) = (Instant::now(), Vec::new());
    loop {
        assert!(start.elapsed() < LIMIT, "no answer");
        conn.flush().ok()?;
        let filled = conn.fill().ok()?;
        while let Some(mut message) = conn.next_message().ok()? {
            if message.object == 2 {
                let event = wl_registry::Event::parse(message.opcode, &mut message.args);
                if let Ok(wl_registry::Event::Global { interface, .. }) = event {
                    found.push(interface.to_owned());
                }
            } else if message.object == 3 {
                wl_callback::Event::parse(message.opcode, &mut message.args).ok()?;
                return Some(found);
            }
        }
        if filled == Fill::Closed {
            return None;
        }
        std::thread::yield_now();
    }
}

/// What a program does that finds the portal's socket as its display: it
/// writes down what it is shown there. A plain test run does nothing.
#[test]
fn as_a_program_at_the_portals_socket() {
    let Some(out) = std::env::var_os(OUT).map(PathBuf::from) else {
        return;
    };
    let display = std::env::var_os("WAYLAND_DISPLAY").unwrap();
    let seen = UnixStream::connect(display).ok().and_then(globals);
    let said = seen.map_or("nobody listens".to_owned(), |all| all.join(" "));
    let child = out.with_extension("child");
    // Once: the one it starts is not to start another.
    if out.extension().is_none() {
        let status = played(&child).status().unwrap();
        assert!(status.success());
    }
    let part = out.with_extension("part");
    fs::write(&part, said).unwrap();
    fs::rename(part, out).unwrap();
}

/// This binary as that program, writing to `out`.
fn played(out: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "as_a_program_at_the_portals_socket"]);
    command.env(OUT, out).stdout(Stdio::null());
    command
}

/// The same as the portal xic runs.
fn portal(out: &Path) -> &'static Privileged {
    // Two test programs saying how they went would write over ours.
    let script = format!(
        "{OUT}='{}' exec '{}' --exact as_a_program_at_the_portals_socket >/dev/null",
        out.display(),
        std::env::current_exe().unwrap().display()
    );
    let argv = ["sh".to_owned(), "-c".to_owned(), script];
    let argv: Vec<&str> = argv.into_iter().map(|a| &*a.leak()).collect();
    Box::leak(Box::new(Privileged {
        name: "a test portal",
        argv: argv.leak(),
        enabled: true,
        keep: Keep::Once,
        way: Way::Listening,
    }))
}

fn until(server: &mut EventLoop, what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < LIMIT, "{what}");
        server.turn(Some(Duration::from_millis(10))).unwrap();
    }
}

const CAPTURE: [&str; 3] = [
    "ext_image_copy_capture_manager_v1",
    "ext_output_image_capture_source_manager_v1",
    "zwlr_layer_shell_v1",
];
/// What only xic's own shell and locker may.
const MORE: [&str; 3] = [
    "ext_session_lock_manager_v1",
    "zwlr_output_manager_v1",
    "xic_shell_v1",
];

#[test]
fn accepts_the_portal_and_what_it_starts_for_capturing_and_nothing_more() {
    let dir = scratch("portal-own");
    let mut server = screen();
    server.listen(&dir).unwrap();
    let out = dir.join("portal");
    server.run_privileged(portal(&out));
    until(&mut server, "it said nothing", || out.exists());
    for file in [&out, &out.with_extension("child")] {
        let seen = fs::read_to_string(file).unwrap();
        let has = |global: &&str| seen.split(' ').any(|one| one == *global);
        assert!(CAPTURE.iter().all(has), "{file:?}: {seen}");
        assert!(!MORE.iter().any(has), "{file:?}: {seen}");
    }
}

/// Ends with the test, however that ends.
struct Ended(Child);

impl Drop for Ended {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn rejects_a_program_that_only_found_the_socket() {
    let dir = scratch("portal-stranger");
    let mut server = screen();
    let name = server.listen(&dir).unwrap().to_owned();
    let out = dir.join("portal");
    server.run_privileged(portal(&out));
    until(&mut server, "it said nothing", || out.exists());
    let socket = dir.join(format!("xic-{name}-portal/wayland"));
    assert!(socket.exists(), "it is there to be found");
    let stranger = dir.join("stranger");
    let mut command = played(&stranger);
    let _ended = Ended(command.env("WAYLAND_DISPLAY", socket).spawn().unwrap());
    until(&mut server, "it said nothing", || stranger.exists());
    for file in [&stranger, &stranger.with_extension("child")] {
        assert_eq!(fs::read_to_string(file).unwrap(), "nobody listens");
    }
}
