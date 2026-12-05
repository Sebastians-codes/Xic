//! A program we run and watch ourselves, with a descriptor that tells the
//! loop when it has ended.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};
use std::process::{self, Command, ExitStatus};

use super::limits;

/// Has every descriptor of ours above standard error close on `exec`. What we
/// open ourselves does already; a driver may not see to it, as NVIDIA's with
/// the pipe it makes when Vulkan starts.
///
/// Done here, before starting, and not in the child: the child would have to
/// be forked from us for it, which takes some fifteen times a plain start.
fn keep_ours() -> io::Result<()> {
    let flags = libc::CLOSE_RANGE_CLOEXEC;
    // SAFETY: changes one flag of descriptors; no memory involved.
    let done = unsafe { libc::syscall(libc::SYS_close_range, 3, u32::MAX, flags) };
    match done {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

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
    /// Starts `command`, the way xic starts anything: the program gets
    /// standard input, output and error, what `command` itself lets through
    /// between fork and exec, and the descriptor limit xic was started with.
    pub fn spawn(mut command: Command) -> io::Result<Self> {
        // Ours was raised for what we hold; not theirs.
        limits::give_back(&mut command);
        Self::spawn_as_is(command)
    }

    /// As `spawn`, for a command that takes the descriptor limit back itself
    /// before it runs anything: we are then not forked for it.
    pub(super) fn spawn_as_is(mut command: Command) -> io::Result<Self> {
        keep_ours()?;
        let mut child = command.spawn()?;
        match pidfd(child.id()) {
            Ok(ended) => Ok(Child { child, ended }),
            Err(error) => {
                // Unwatched, so there is nothing to collect it by; it is
                // not waited for.
                let _ = child.kill();
                let _ = child.try_wait();
                Err(error)
            }
        }
    }

    /// Its process id.
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Ends it now; `reap` then says how it went.
    pub fn kill(&mut self) {
        // Fails harmlessly for one that has ended already.
        let _ = self.child.kill();
    }

    /// Whether it has ended, without waiting.
    pub fn has_ended(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// How it ended: only once `ended` or `has_ended` says it has, or this
    /// waits.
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
        // Only when xic itself is going: nothing waits, and what has not
        // ended by now is collected by whoever takes over our children.
        // Both fail harmlessly for a child already collected.
        let _ = self.child.kill();
        let _ = self.child.try_wait();
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::fd::{AsRawFd, RawFd};
    use std::path::PathBuf;
    use std::process::Stdio;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use super::*;
    use crate::backend::trusted;
    use crate::scratch::Scratch;

    /// Held by each test that leaves a descriptor open to be passed on, from
    /// before it does until its program has been checked: the table is all
    /// the tests', and one made between another's marking and its fork would
    /// reach that one's program.
    static LEAKING: Mutex<()> = Mutex::new(());

    fn alone() -> MutexGuard<'static, ()> {
        LEAKING.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A descriptor above the usual ones that an `exec` would pass on, as the
    /// NVIDIA driver's pipe is.
    fn leaked(at: RawFd) -> OwnedFd {
        let file = fs::File::open("/dev/null").unwrap();
        // SAFETY: duplicates our descriptor onto a number nothing uses here.
        let made = unsafe { libc::dup2(file.as_raw_fd(), at) };
        assert_eq!(made, at);
        // SAFETY: a descriptor just made, and ours.
        unsafe { OwnedFd::from_raw_fd(made) }
    }

    /// Where a started program writes, and the directory it goes with.
    fn output(name: &str) -> (Scratch, PathBuf) {
        let dir = Scratch::beside_the_tests(name);
        let path = dir.join("fds");
        (dir, path)
    }

    fn listed(path: &PathBuf) -> Vec<RawFd> {
        let said = fs::read_to_string(path).unwrap();
        let mut fds: Vec<RawFd> = said
            .split_whitespace()
            .map(|f| f.parse().unwrap())
            .collect();
        fds.sort_unstable();
        fds
    }

    /// What `ls` has open: what it was started with, and the folder it reads
    /// on the lowest number free.
    fn listing(command: &mut Command, path: &PathBuf) {
        command.arg("/proc/self/fd").stdin(Stdio::null());
        command.stdout(fs::File::create(path).unwrap());
    }

    #[test]
    fn a_started_program_gets_no_descriptor_it_was_not_meant_to() {
        let _alone = alone();
        let _stray = leaked(200);
        let (_dir, path) = output("plain");
        let mut command = Command::new("ls");
        listing(&mut command, &path);
        assert!(Child::spawn(command).unwrap().reap().unwrap().success());
        assert_eq!(listed(&path), [0, 1, 2, 3]);
    }

    #[test]
    fn a_trusted_program_gets_its_socket_besides_and_nothing_else() {
        let _alone = alone();
        let _stray = leaked(201);
        let (_dir, path) = output("trusted");
        let (child, _socket) = trusted::start(&["ls", "/proc/self/fd"], |command| {
            command.stdout(fs::File::create(&path).unwrap());
            command.env("PATH", "/usr/bin:/bin");
        })
        .unwrap();
        // The socket's number is what the program is told.
        let started = std::time::Instant::now();
        let mut child = child;
        while !child.has_ended() {
            assert!(started.elapsed().as_secs() < 2, "never ended");
            std::thread::yield_now();
        }
        let fds = listed(&path);
        assert_eq!(fds.len(), 5, "{fds:?}");
        assert!(!fds.contains(&200) && !fds.contains(&201), "{fds:?}");
    }
}
