//! Signals that ask xic to end: it leaves in order, with its sockets gone.
//! The binary, nested in a fake host. Alone in its file, since a started
//! process shares the test's sockets until it is running.

mod host;

use std::fs;
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use host::Host;

const LIMIT: Duration = Duration::from_secs(2);

/// What is in `dir`, but for the host's socket.
fn left(dir: &Path) -> Vec<String> {
    let entries = fs::read_dir(dir).unwrap();
    let names = entries.map(|e| e.unwrap().file_name().into_string().unwrap());
    let mut names: Vec<_> = names.filter(|n| n != "host").collect();
    names.sort();
    names
}

fn default_signals() -> std::io::Result<()> {
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the default action of a signal.
        if unsafe { libc::signal(signal, libc::SIG_DFL) } == libc::SIG_ERR {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// An xic with its runtime directory in `dir`, and the host it runs in, once
/// it listens. Nothing it would start is there to be found.
fn start(dir: &Path) -> (Child, Host) {
    let listener = UnixListener::bind(dir.join("host")).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_xic"));
    command
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
        .env("WAYLAND_DISPLAY", dir.join("host"))
        .env("XDG_RUNTIME_DIR", dir)
        .env("XIC_RENDERER", "cpu")
        .env("PATH", dir.join("nothing"));
    // Whatever whoever runs the tests ignores, this xic starts with none.
    // SAFETY: between fork and exec only `signal` runs, which is safe there.
    unsafe { command.pre_exec(default_signals) };
    let child = command.spawn().unwrap();
    let began = Instant::now();
    let mut host = None;
    while !dir.join("xic-wayland-0.sock").exists() {
        if let Ok((socket, _)) = listener.accept() {
            socket.set_nonblocking(true).unwrap();
            host = Some(Host::serving(socket));
        }
        host.iter_mut().for_each(Host::serve);
        assert!(began.elapsed() < LIMIT, "xic never listened");
        std::thread::yield_now();
    }
    (child, host.expect("a connection"))
}

#[test]
fn a_signal_to_end_leaves_no_socket_behind() {
    for signal in ["TERM", "INT", "HUP"] {
        let name = format!("sig-{signal}-{}", std::process::id());
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let (mut child, mut host) = start(&dir);
        let sockets = ["wayland-0", "wayland-0.lock", "xic-wayland-0.sock"];
        assert_eq!(left(&dir), sockets);
        let kill = Command::new("kill")
            .arg(format!("-{signal}"))
            .arg(child.id().to_string())
            .status()
            .unwrap();
        assert!(kill.success());
        let began = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            host.serve();
            assert!(began.elapsed() < LIMIT, "{signal}: xic did not end");
            std::thread::yield_now();
        };
        assert!(status.success(), "{signal}: {status}");
        assert_eq!(left(&dir), [""; 0], "{signal}");
        fs::remove_dir_all(dir).unwrap();
    }
}
