//! `xic dump` and `xic set` as typed: the binary against a listening xic.
//! Alone in its file, since a started process shares the test's sockets until
//! it is running.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use layout::Size;
use xic::backend::Event;
use xic::event_loop::{EventLoop, Input};
use xic::server::Settings;

/// Runs `xic ARGS` as from inside `server`'s session, turning the server
/// until it ends.
fn run(server: &mut EventLoop, socket: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xic"));
    command.args(args).env("XIC_SOCKET", socket);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let start = Instant::now();
    // What it prints here fits a pipe: it never waits for us to read.
    while child.try_wait().unwrap().is_none() {
        server.turn(Some(Duration::from_millis(1))).unwrap();
        assert!(start.elapsed() < Duration::from_secs(2), "{args:?}");
    }
    child.wait_with_output().unwrap()
}

#[test]
fn the_command_line_dumps_sets_and_fails_clearly() {
    let name = format!("cb-{}", std::process::id());
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut server = EventLoop::headless(Settings::default());
    let size = Size { w: 800, h: 600 };
    server.input(Input::Backend(Event::Resized(size)));
    server.listen(&dir).unwrap();
    let socket = dir.join("xic-wayland-0.sock");
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();

    let dumped = run(&mut server, &socket, &["dump"]);
    assert!(dumped.status.success(), "{dumped:?}");
    assert_eq!(text(&dumped.stdout), server.dump());

    let set = run(&mut server, &socket, &["set", "gaps", "11"]);
    assert!(set.status.success() && set.stdout.is_empty(), "{set:?}");
    let listed = run(&mut server, &socket, &["set"]);
    assert!(text(&listed.stdout).contains("gaps 11 "), "{listed:?}");

    for (args, why) in [
        (&["set", "gap", "1"][..], "unknown setting \"gap\""),
        (&["set", "gaps", "-1"], "gaps takes pixels"),
        (&["set", "gaps"], "gaps needs a value"),
    ] {
        let failed = run(&mut server, &socket, args);
        assert!(!failed.status.success(), "{failed:?}");
        assert!(text(&failed.stderr).contains(why), "{failed:?}");
    }
    let gone = run(&mut server, &dir.join("absent"), &["dump"]);
    assert!(!gone.status.success());
    assert!(text(&gone.stderr).contains("cannot ask xic at"), "{gone:?}");
    drop(server);
    fs::remove_dir_all(dir).unwrap();
}
