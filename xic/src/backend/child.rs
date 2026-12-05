//! A program we run and watch ourselves, with a descriptor that tells the
//! loop when it has ended.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};
use std::process::{self, Command, ExitStatus};

pub struct Child {
    child: process::Child,
    /// Readable once it has ended.
    ended: OwnedFd,
}

fn pidfd(pid: u32) -> io::Result<OwnedFd> {
    // SAFETY: a plain system call on our own child's pid, which cannot have
    // been reused before we wait for it.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    match i32::try_from(fd) {
        // SAFETY: a descriptor the kernel just gave us.
        Ok(fd) if fd >= 0 => Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
        _ => Err(io::Error::last_os_error()),
    }
}

impl Child {
    pub fn spawn(mut command: Command) -> io::Result<Self> {
        let mut child = command.spawn()?;
        match pidfd(child.id()) {
            Ok(ended) => Ok(Child { child, ended }),
            Err(error) => {
                // Unwatched it would be left behind.
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    /// Ends it now; `reap` then says how it went.
    pub fn kill(&mut self) {
        // Fails harmlessly for one that has ended already.
        let _ = self.child.kill();
    }

    /// How it ended, once `ended` says it has or `kill` was called.
    pub fn reap(mut self) -> io::Result<ExitStatus> {
        self.child.wait()
    }
}

impl AsFd for Child {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.ended.as_fd()
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // Both fail harmlessly for a child already waited for.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
