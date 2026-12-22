//! The locker's tie to its compositor: hearing when that is gone, and keeping
//! to one locker per compositor.

use wayland_client::backend::{ReadEventsGuard, WaylandError};

/// Reads what the compositor sent. False once the connection is gone, which
/// nothing else tells: dispatching goes on finding no events, without an error.
pub fn read(guard: ReadEventsGuard) -> bool {
    match guard.read() {
        Ok(_) => true,
        Err(WaylandError::Io(e)) => e.kind() == std::io::ErrorKind::WouldBlock,
        Err(_) => false,
    }
}

/// The lock file that keeps a second locker from `display`, in the runtime
/// directory. Another compositor's locker holds another file: one left over
/// from a session that ended must not keep the next from locking. None over a
/// connection handed to us: xic starts one locker at a time, and a login
/// waits for it.
pub fn instance_file(handed: bool, display: Option<&str>) -> Option<String> {
    let display = display.unwrap_or("wayland-0").replace('/', "_");
    (!handed).then(|| format!("xiq-lock-{display}.lock"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixStream;
    use wayland_client::Connection;

    fn pair() -> (Connection, UnixStream) {
        let (ours, theirs) = UnixStream::pair().unwrap();
        (Connection::from_socket(ours).unwrap(), theirs)
    }

    #[test]
    fn a_compositor_that_is_gone_ends_the_locker() {
        let (conn, compositor) = pair();
        drop(compositor);
        assert!(!read(conn.prepare_read().unwrap()));
    }

    #[test]
    fn a_compositor_with_nothing_to_say_keeps_the_locker() {
        let (conn, _compositor) = pair();
        assert!(read(conn.prepare_read().unwrap()));
    }

    #[test]
    fn a_locker_left_from_another_compositor_does_not_keep_this_one_out() {
        assert_ne!(instance_file(false, Some("wayland-1")), instance_file(false, Some("wayland-0")));
        assert_eq!(instance_file(true, Some("wayland-0")), None);
    }

    #[test]
    fn two_lockers_of_one_compositor_share_a_file() {
        assert_eq!(instance_file(false, Some("wayland-1")).as_deref(), Some("xiq-lock-wayland-1.lock"));
        assert_eq!(instance_file(false, Some("/run/user/1000/wayland-1")).as_deref(), Some("xiq-lock-_run_user_1000_wayland-1.lock"));
    }
}
