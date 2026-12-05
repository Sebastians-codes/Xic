use std::io::Read;
use std::time::Duration;

use super::*;

/// A fresh place for a socket; short, as socket paths must be.
fn place(name: &str) -> PathBuf {
    let file = format!("xicc-{name}-{}", std::process::id());
    let path = std::env::current_exe().unwrap().with_file_name(file);
    let _ = fs::remove_file(&path);
    path
}

#[test]
fn accepts_its_own_user() {
    assert!(allowed(1000, 1000));
    let socket = ControlSocket::bind(place("own")).unwrap();
    let _peer = UnixStream::connect(socket.path()).unwrap();
    assert!(socket.accept().unwrap().is_some());
    assert!(socket.accept().unwrap().is_none());
}

#[test]
fn rejects_any_other_user_root_included() {
    assert!(!allowed(1001, 1000));
    assert!(!allowed(0, 1000));
    let mut socket = ControlSocket::bind(place("other")).unwrap();
    socket.owner = socket.owner.wrapping_add(1);
    let mut peer = UnixStream::connect(socket.path()).unwrap();
    assert!(socket.accept().unwrap().is_none());
    // Closed, unheard.
    peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    assert_eq!(peer.read(&mut [0]).unwrap(), 0);
}

#[test]
fn it_is_its_owners_alone_and_goes_with_xic() {
    let path = place("mode");
    // What a crashed xic left does not stop the next.
    fs::write(&path, "stale").unwrap();
    let socket = ControlSocket::bind(path.clone()).unwrap();
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    drop(socket);
    assert!(!path.exists());
}
