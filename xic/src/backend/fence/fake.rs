//! Stand-in fences for tests without a GPU: a descriptor counts as being
//! written until the test says it is done.

use std::cell::RefCell;
use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::rc::Rc;

#[derive(Debug, Default)]
struct Written {
    /// The file written to, by its inode.
    file: u64,
    /// Told when it is done.
    waiting: Vec<UnixStream>,
}

/// Shared by the test and the server it drives.
#[derive(Clone, Debug, Default)]
pub struct Fake {
    busy: Rc<RefCell<Vec<Written>>>,
}

fn file(fd: &OwnedFd) -> io::Result<u64> {
    Ok(std::fs::File::from(fd.try_clone()?).metadata()?.ino())
}

impl Fake {
    /// Something starts writing to the file of `fd`.
    pub fn start(&self, fd: &OwnedFd) -> io::Result<()> {
        let file = file(fd)?;
        let waiting = Vec::new();
        self.busy.borrow_mut().push(Written { file, waiting });
        Ok(())
    }

    /// It is done: whoever waits hears of it.
    pub fn finish(&self, fd: &OwnedFd) -> io::Result<()> {
        let file = file(fd)?;
        self.busy.borrow_mut().retain_mut(|written| {
            if written.file != file {
                return true;
            }
            for waiting in &mut written.waiting {
                // A waiter that is gone needs no telling.
                let _ = waiting.write_all(&[1]);
            }
            false
        });
        Ok(())
    }

    pub(super) fn written(&self, fd: &OwnedFd) -> io::Result<Option<OwnedFd>> {
        let file = file(fd)?;
        let mut busy = self.busy.borrow_mut();
        let Some(written) = busy.iter_mut().find(|w| w.file == file) else {
            return Ok(None);
        };
        let (ours, theirs) = UnixStream::pair()?;
        written.waiting.push(ours);
        Ok(Some(theirs.into()))
    }
}
