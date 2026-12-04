//! Waiting for source files to change, through inotify: no polling. For
//! `scripts/dev.sh`, by way of the `xic-watch` tool.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::time::Duration;

use super::poll::PollSet;

/// Changes closer together than this are one change: editors write in steps.
const QUIET: Duration = Duration::from_millis(100);

const EVENTS: u32 = libc::IN_CLOSE_WRITE
    | libc::IN_CREATE
    | libc::IN_DELETE
    | libc::IN_MOVED_FROM
    | libc::IN_MOVED_TO;

/// Size of `inotify_event` without its name.
const HEAD: usize = 16;

pub struct Watcher {
    events: File,
    polled: PollSet,
}

/// Whether a change to this name can change what gets built.
pub fn relevant(name: &str, directory: bool) -> bool {
    if name.starts_with('.') {
        return false;
    }
    if directory {
        return name != "target";
    }
    [".rs", ".xml", ".toml"]
        .iter()
        .any(|end| name.ends_with(end))
}

/// Whether any of the events in a read concerns the build.
fn concerns(mut events: &[u8]) -> bool {
    let word = |bytes: &[u8], at: usize| -> Option<u32> {
        Some(u32::from_ne_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
    };
    while let (Some(mask), Some(length)) = (word(events, 4), word(events, 12)) {
        // Events were lost: anything may have changed.
        if mask & libc::IN_Q_OVERFLOW != 0 {
            return true;
        }
        let end = HEAD + length as usize;
        let Some(name) = events.get(HEAD..end) else {
            break;
        };
        let name = name.split(|&b| b == 0).next().unwrap_or_default();
        let name = String::from_utf8_lossy(name);
        if relevant(&name, mask & libc::IN_ISDIR != 0) {
            return true;
        }
        events = &events[end..];
    }
    false
}

impl Watcher {
    pub fn new() -> io::Result<Self> {
        // SAFETY: inotify_init1 takes only flags.
        let raw = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a descriptor we just created and nothing else owns.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        Ok(Watcher {
            events: File::from(fd),
            polled: PollSet::default(),
        })
    }

    fn add(&mut self, directory: &Path) -> io::Result<()> {
        let path = std::ffi::CString::new(directory.as_os_str().as_bytes())?;
        // SAFETY: `path` is NUL-terminated and outlives the call.
        let watch =
            unsafe { libc::inotify_add_watch(self.events.as_raw_fd(), path.as_ptr(), EVENTS) };
        if watch < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Watches a directory and those below it, hidden ones and build output
    /// aside. Watching one again changes nothing.
    pub fn add_tree(&mut self, directory: &Path) -> io::Result<()> {
        self.add(directory)?;
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let name = entry.file_name();
            // One that cannot be told apart is gone already.
            let below = entry.file_type().is_ok_and(|t| t.is_dir());
            if below && relevant(&name.to_string_lossy(), true) {
                self.add_below(&entry.path())?;
            }
        }
        Ok(())
    }

    /// A directory found while walking may be gone before it is watched.
    fn add_below(&mut self, directory: &Path) -> io::Result<()> {
        match self.add_tree(directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    /// Reads once if something arrives in time: whether it concerns the build.
    fn read(&mut self, timeout: Option<Duration>) -> io::Result<Option<bool>> {
        self.polled.clear();
        self.polled.watch(self.events.as_fd(), false);
        if self.polled.wait(timeout)? == 0 {
            return Ok(None);
        }
        let mut buffer = [0; 4096];
        let length = self.events.read(&mut buffer)?;
        Ok(Some(concerns(&buffer[..length])))
    }

    /// Waits for a change to the sources and for it to be over. False if the
    /// timeout passed first (`None`: wait for ever).
    pub fn wait(&mut self, timeout: Option<Duration>) -> io::Result<bool> {
        loop {
            match self.read(timeout)? {
                None => return Ok(false),
                Some(false) => {}
                Some(true) => break,
            }
        }
        while self.read(Some(QUIET))?.is_some() {}
        Ok(true)
    }
}

#[cfg(test)]
mod tests;
