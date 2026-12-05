use std::os::unix::net::UnixStream;
use std::process::Command;
use std::time::{Duration, Instant};

use super::*;
use crate::scratch::Scratch;

fn abstract_connect(path: &Path) -> io::Result<UnixStream> {
    let name = SocketAddr::from_abstract_name(path.as_os_str().as_bytes())?;
    UnixStream::connect_addr(&name)
}

#[test]
fn accepts_the_first_display_nobody_holds_and_holds_it_until_dropped() {
    let root = Scratch::beside_the_tests("x-free");
    let held = XDisplay::claim(&root).unwrap();
    assert_eq!(held.number, 0);
    let said = fs::read_to_string(root.join(".X0-lock")).unwrap();
    assert_eq!(said, format!("{:>10}\n", std::process::id()));
    let socket = root.join(".X11-unix/X0");
    UnixStream::connect(&socket).unwrap();
    abstract_connect(&socket).unwrap();
    assert_eq!(XDisplay::claim(&root).unwrap().number, 1);
    drop(held);
    assert!(!root.join(".X0-lock").exists() && !socket.exists());
    // A child another test is starting has the socket too, until it runs.
    let dropped = Instant::now();
    while abstract_connect(&socket).is_ok() {
        assert!(
            dropped.elapsed() < Duration::from_secs(1),
            "still listening"
        );
        std::thread::yield_now();
    }
}

#[test]
fn rejects_a_display_with_another_s_lock_or_socket() {
    let root = Scratch::beside_the_tests("x-taken");
    fs::create_dir(root.join(".X11-unix")).unwrap();
    // A living process's, rubbish, a dangling link, a socket without a lock
    // and an abstract socket someone listens on.
    fs::write(root.join(".X0-lock"), "         1\n").unwrap();
    fs::write(root.join(".X1-lock"), "").unwrap();
    std::os::unix::fs::symlink("/nowhere", root.join(".X2-lock")).unwrap();
    fs::write(root.join(".X11-unix/X3"), "").unwrap();
    let fourth = root.join(".X11-unix/X4");
    let name = SocketAddr::from_abstract_name(fourth.as_os_str().as_bytes()).unwrap();
    let _theirs = UnixListener::bind_addr(&name).unwrap();
    assert_eq!(XDisplay::claim(&root).unwrap().number, 5);
    for taken in 0..=2 {
        let lock = root.join(format!(".X{taken}-lock"));
        assert!(lock.symlink_metadata().is_ok(), "{taken} was removed");
    }
    assert!(root.join(".X11-unix/X3").exists());
    assert!(!root.join(".X3-lock").exists() && !root.join(".X4-lock").exists());
}

#[test]
fn accepts_a_display_whose_holder_is_gone() {
    let root = Scratch::beside_the_tests("x-stale");
    fs::create_dir(root.join(".X11-unix")).unwrap();
    let mut gone = Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    fs::write(root.join(".X0-lock"), format!("{:>10}\n", gone.id())).unwrap();
    fs::write(root.join(".X11-unix/X0"), "").unwrap();
    let held = XDisplay::claim(&root).unwrap();
    assert_eq!(held.number, 0);
    UnixStream::connect(root.join(".X11-unix/X0")).unwrap();
}
