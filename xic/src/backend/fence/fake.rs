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

#[derive(Debug, Default)]
struct Points {
    /// The timeline's file, by its inode.
    file: u64,
    /// The highest point signalled.
    reached: u64,
    waiting: Vec<(u64, UnixStream)>,
}

/// Shared by the test and the server it drives.
#[derive(Clone, Debug, Default)]
pub struct Fake {
    busy: Rc<RefCell<Vec<Written>>>,
    timelines: Rc<RefCell<Vec<Points>>>,
}

/// One timeline of a [`Fake`].
#[derive(Debug)]
pub struct Timeline {
    fake: Fake,
    file: u64,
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

    fn points<R>(&self, file: u64, with: impl FnOnce(&mut Points) -> R) -> R {
        let mut timelines = self.timelines.borrow_mut();
        let at = timelines.iter().position(|t| t.file == file);
        let at = at.unwrap_or_else(|| {
            timelines.push(Points {
                file,
                ..Points::default()
            });
            timelines.len() - 1
        });
        with(&mut timelines[at])
    }

    /// Any regular file stands for a timeline; anything else is refused.
    pub(super) fn timeline(&self, fd: &OwnedFd) -> io::Result<Timeline> {
        let found = std::fs::File::from(fd.try_clone()?).metadata()?;
        if !found.is_file() {
            return Err(io::Error::other("not a timeline"));
        }
        Ok(Timeline {
            fake: self.clone(),
            file: found.ino(),
        })
    }

    /// Signals a point of the timeline of `fd`, and with it all before it.
    pub fn signal(&self, fd: &OwnedFd, point: u64) -> io::Result<()> {
        self.reach(file(fd)?, point);
        Ok(())
    }

    /// The highest point signalled on the timeline of `fd`.
    pub fn reached(&self, fd: &OwnedFd) -> io::Result<u64> {
        Ok(self.points(file(fd)?, |t| t.reached))
    }

    fn reach(&self, file: u64, point: u64) {
        self.points(file, |t| {
            t.reached = t.reached.max(point);
            let reached = t.reached;
            t.waiting.retain_mut(|(wanted, waiting)| {
                if *wanted > reached {
                    return true;
                }
                // A waiter that is gone needs no telling.
                let _ = waiting.write_all(&[1]);
                false
            });
        });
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

impl Timeline {
    pub(super) fn wait(&self, point: u64) -> io::Result<Option<OwnedFd>> {
        self.fake.points(self.file, |t| {
            if t.reached >= point {
                return Ok(None);
            }
            let (ours, theirs) = UnixStream::pair()?;
            t.waiting.push((point, ours));
            Ok(Some(theirs.into()))
        })
    }

    pub(super) fn signal(&self, point: u64) -> io::Result<()> {
        self.fake.reach(self.file, point);
        Ok(())
    }
}
