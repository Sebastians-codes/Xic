//! `xkbcli compile-keymap`, the system's keymap compiler, run for one keymap.
//! It writes into memory of a fixed size, so it can neither fill ours nor
//! wait for us to read; what it complains of goes where our log does.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::FileExt;
use std::process::{Command, Stdio};

use super::child::Child;
use super::shm;

pub struct Compiling {
    child: Child,
    written: File,
    room: usize,
}

impl Compiling {
    /// Has the program `argv` compile what `arguments` say into at most
    /// `room` bytes.
    pub fn start(argv: &[&str], arguments: &[String], room: usize) -> io::Result<Self> {
        let [program, first @ ..] = argv else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        let written = shm::bounded(room as u64)?;
        let mut command = Command::new(program);
        command.args(first).args(arguments);
        command.stdin(Stdio::null()).stdout(written.try_clone()?);
        Ok(Compiling {
            child: Child::spawn(command)?,
            written: written.into(),
            room,
        })
    }

    /// The program alone, to be ended.
    pub fn give_up(self) -> Child {
        self.child
    }

    /// What it wrote, or how it failed. Only once its descriptor says that
    /// it has ended, or this waits.
    pub fn finish(self) -> io::Result<String> {
        let status = self.child.reap()?;
        if !status.success() {
            return Err(io::Error::other(status.to_string()));
        }
        let mut bytes = vec![0; self.room];
        self.written.read_exact_at(&mut bytes, 0)?;
        // What it did not write is still zeros.
        let end = bytes.iter().position(|&b| b == 0);
        let end = end.ok_or(io::ErrorKind::FileTooLarge)?;
        bytes.truncate(end);
        String::from_utf8(bytes).map_err(io::Error::other)
    }
}

/// Readable once it has ended.
impl AsFd for Compiling {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.child.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

    /// What comes of a compiler that is this shell script.
    fn compiled(script: &str) -> io::Result<String> {
        let dir = Scratch::beside_the_tests("xkbcli");
        let path = dir.join("compiler");
        std::fs::write(&path, script)?;
        // Read by the shell, not run: another test's program may still hold
        // it open for writing.
        let argv = ["/bin/sh", path.to_str().unwrap()];
        let arguments = ["--layout", "us; x"].map(str::to_owned);
        Compiling::start(&argv, &arguments, 64)?.finish()
    }

    #[test]
    fn accepts_what_a_compiler_wrote_as_it_is() {
        let said = compiled("printf '%s|' \"$@\"").unwrap();
        assert_eq!(said, "--layout|us; x|");
    }

    #[test]
    fn rejects_a_failure_too_much_and_what_is_no_text() {
        let failed = compiled("echo half; exit 1").unwrap_err();
        assert!(failed.to_string().contains("exit status: 1"), "{failed}");
        let long = compiled("printf '%064d' 1").unwrap_err();
        assert_eq!(long.kind(), io::ErrorKind::FileTooLarge);
        assert!(compiled("printf '\\377'").is_err());
    }

    #[test]
    fn a_compiler_that_is_not_there_is_said_to_be_missing() {
        let error = Compiling::start(&["/nonexistent/xkbcli"], &[], 64).err();
        assert_eq!(error.map(|e| e.kind()), Some(io::ErrorKind::NotFound));
    }
}
