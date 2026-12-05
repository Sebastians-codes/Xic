use std::io::Read;
use std::time::Duration;

use super::*;
use crate::scratch::Scratch;

/// A fresh place for a socket, and the directory it goes with.
fn place(name: &str) -> (Scratch, PathBuf) {
    let dir = Scratch::beside_the_tests(name);
    let path = dir.join("s");
    (dir, path)
}

#[test]
fn accepts_its_own_user() {
    assert!(allowed(1000, 1000));
    let (_dir, path) = place("own");
    let socket = ControlSocket::bind(path).unwrap();
    let _peer = UnixStream::connect(socket.path()).unwrap();
    assert!(socket.accept().unwrap().is_some());
    assert!(socket.accept().unwrap().is_none());
}

#[test]
fn rejects_any_other_user_root_included() {
    assert!(!allowed(1001, 1000));
    assert!(!allowed(0, 1000));
    let (_dir, path) = place("other");
    let mut socket = ControlSocket::bind(path).unwrap();
    socket.owner = socket.owner.wrapping_add(1);
    let mut peer = UnixStream::connect(socket.path()).unwrap();
    assert!(socket.accept().unwrap().is_none());
    // Closed, unheard.
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
}

#[test]
fn it_is_its_owners_alone_and_goes_with_xic() {
    let (_dir, path) = place("mode");
    // What a crashed xic left does not stop the next.
    fs::write(&path, "stale").unwrap();
    let socket = ControlSocket::bind(path.clone()).unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    drop(socket);
    assert!(!path.exists());
}
