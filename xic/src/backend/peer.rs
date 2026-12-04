//! Which program is at the other end of a client socket.

use std::path::PathBuf;

use wire::conn::Conn;

/// The peer's executable (`SO_PEERCRED`, then `/proc/<pid>/exe`); `None` when
/// it cannot be told, which callers must treat as untrusted.
pub fn executable(conn: &Conn) -> Option<PathBuf> {
    let pid = conn.peer_pid().ok().filter(|&pid| pid > 0)?;
    std::fs::read_link(format!("/proc/{pid}/exe")).ok()
}
