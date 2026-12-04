//! The process X11 programs go through, `xwayland-satellite`: a free X
//! display for it, running it as our child, and a descriptor that tells the
//! loop when it has ended.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;
use std::process::{Command, Stdio};

use super::child::Child;

/// The X displays tried, from `:0` up.
const DISPLAYS: u32 = 33;

/// The first display with neither a lock file nor a socket under `root`
/// (`/tmp`, where X keeps them).
pub fn free_display(root: &Path) -> Option<u32> {
    (0..DISPLAYS).find(|n| {
        let lock = root.join(format!(".X{n}-lock"));
        let socket = root.join(format!(".X11-unix/X{n}"));
        // A dangling link is taken too.
        [lock, socket]
            .iter()
            .all(|path| path.symlink_metadata().is_err())
    })
}

pub struct Satellite {
    child: Child,
    pub display: u32,
}

impl Satellite {
    /// Runs `program :display` with what `prepare` adds to its environment.
    pub fn start(
        program: &str,
        display: u32,
        prepare: impl FnOnce(&mut Command),
    ) -> io::Result<Self> {
        let mut command = Command::new(program);
        command.arg(format!(":{display}")).env_remove("DISPLAY");
        command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        prepare(&mut command);
        Ok(Satellite {
            child: Child::spawn(command)?,
            display,
        })
    }

    /// How it ended, once its descriptor says it has.
    pub fn reap(self) -> String {
        match self.child.reap() {
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        }
    }
}

impl AsFd for Satellite {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.child.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;

    fn root(name: &str) -> PathBuf {
        let dir = std::env::current_exe().unwrap();
        let dir = dir.with_extension(format!("x-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".X11-unix")).unwrap();
        dir
    }

    #[test]
    fn accepts_the_first_display_nobody_holds() {
        assert_eq!(free_display(&root("free")), Some(0));
    }

    #[test]
    fn rejects_a_display_with_a_lock_or_a_socket() {
        let dir = root("taken");
        fs::write(dir.join(".X0-lock"), "1").unwrap();
        fs::write(dir.join(".X11-unix/X1"), "").unwrap();
        std::os::unix::fs::symlink("/nowhere", dir.join(".X2-lock")).unwrap();
        assert_eq!(free_display(&dir), Some(3));
        for n in 0..DISPLAYS {
            fs::write(dir.join(format!(".X{n}-lock")), "1").unwrap_or_default();
        }
        assert_eq!(free_display(&dir), None);
    }
}
