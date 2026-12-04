//! Clients' synchronization timelines, as the server uses them: the kernel's,
//! or stand-ins for tests.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::rc::Rc;

use super::fake::Fake;
use crate::backend::syncobj;

/// Where the server gets timelines from.
#[derive(Debug)]
pub enum Timelines {
    Kernel(Rc<syncobj::Device>),
    Fake(Fake),
}

impl Timelines {
    /// The timeline a client shared.
    pub fn import(&self, fd: &OwnedFd) -> io::Result<Timeline> {
        match self {
            Timelines::Kernel(device) => device.import(fd.as_fd()).map(Timeline::Kernel),
            Timelines::Fake(fake) => Ok(Timeline::Fake(fake.timeline(fd)?)),
        }
    }
}

#[derive(Debug)]
pub enum Timeline {
    Kernel(syncobj::Timeline),
    Fake(super::fake::Timeline),
}

impl Timeline {
    /// `None` if `point` has signalled, or else what turns readable when it
    /// does.
    pub fn wait(&self, point: u64) -> io::Result<Option<OwnedFd>> {
        match self {
            Timeline::Kernel(timeline) => match timeline.reached(point)? {
                true => Ok(None),
                false => timeline.watch(point).map(Some),
            },
            Timeline::Fake(timeline) => timeline.wait(point),
        }
    }

    /// Signals `point` once nothing uses `buffer` any more.
    pub fn release(&self, point: u64, buffer: Option<BorrowedFd<'_>>) -> io::Result<()> {
        match self {
            Timeline::Kernel(timeline) => {
                let fenced = buffer.map(|b| {
                    let fence = super::of(b)?;
                    timeline.signal_after(point, fence.as_fd())
                });
                match fenced {
                    Some(Ok(())) => Ok(()),
                    // Without the buffer's fences it is given back at once.
                    _ => timeline.signal(point),
                }
            }
            Timeline::Fake(timeline) => timeline.signal(point),
        }
    }
}
