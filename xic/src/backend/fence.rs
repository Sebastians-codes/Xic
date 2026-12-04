//! The kernel's fences on dmabufs: how work on a shared buffer is told to
//! whoever else uses it without anyone waiting on the CPU. A fence is a
//! `sync_file`, readable once the work is done.

mod fake;
mod timeline;

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

pub use fake::Fake;
pub use timeline::{Timeline, Timelines};

use super::poll;

/// `_IOWR('b', 2, struct dma_buf_export_sync_file)`.
const EXPORT_SYNC_FILE: libc::Ioctl = 0xC008_6202;

/// The fence of everything that uses a dmabuf now: a writer to it waits for
/// all of it.
pub fn of(dmabuf: BorrowedFd<'_>) -> io::Result<OwnedFd> {
    let mut argument = SyncFile {
        flags: SYNC_WRITE,
        fd: -1,
    };
    // SAFETY: the request reads and writes only the structure.
    match unsafe { libc::ioctl(dmabuf.as_raw_fd(), EXPORT_SYNC_FILE, &raw mut argument) } {
        // SAFETY: a new descriptor that is ours.
        0 => Ok(unsafe { OwnedFd::from_raw_fd(argument.fd) }),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Where the server asks whether a client's buffer is ready.
#[derive(Debug, Default)]
pub enum Fences {
    #[default]
    Kernel,
    Fake(Fake),
}

impl Fences {
    /// Whether whoever writes to a dmabuf is still at it: `None` if not, or
    /// what turns readable when it is done.
    pub fn written(&self, dmabuf: &OwnedFd) -> io::Result<Option<OwnedFd>> {
        match self {
            // A dmabuf reads as ready once its writers are done.
            Fences::Kernel => match poll::ready(dmabuf.as_fd())? {
                true => Ok(None),
                false => dmabuf.try_clone().map(Some),
            },
            Fences::Fake(fake) => fake.written(dmabuf),
        }
    }
}

/// `_IOW('b', 3, struct dma_buf_import_sync_file)`.
const IMPORT_SYNC_FILE: libc::Ioctl = 0x4008_6203;
const SYNC_READ: u32 = 1;
const SYNC_WRITE: u32 = 2;

/// What the fenced work does to the buffer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Only writers have to wait for it.
    Read,
    /// Everyone has to wait for it.
    Write,
}

#[repr(C)]
struct SyncFile {
    flags: u32,
    fd: i32,
}

/// Adds `fence` to a dmabuf: whoever synchronizes with the buffer implicitly,
/// or asks it for its fences, waits for it. Fails on kernels before 6.0.
pub fn attach(dmabuf: BorrowedFd<'_>, fence: BorrowedFd<'_>, access: Access) -> io::Result<()> {
    let argument = SyncFile {
        flags: match access {
            Access::Read => SYNC_READ,
            Access::Write => SYNC_WRITE,
        },
        fd: fence.as_raw_fd(),
    };
    // SAFETY: the request reads only the structure, which lives across the
    // call; on a descriptor of another kind the kernel refuses it.
    let done = unsafe { libc::ioctl(dmabuf.as_raw_fd(), IMPORT_SYNC_FILE, &raw const argument) };
    match done {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;

    use super::*;

    #[test]
    fn accepts_a_buffer_nobody_writes_and_holds_back_one_being_written() {
        let file: OwnedFd = std::fs::File::open("/dev/null").unwrap().into();
        assert!(Fences::Kernel.written(&file).unwrap().is_none());
        let (reading, _writer) = std::io::pipe().unwrap();
        assert!(Fences::Kernel.written(&reading.into()).unwrap().is_some());
    }

    #[test]
    fn rejects_a_descriptor_that_is_no_dmabuf() {
        let file = std::fs::File::open("/dev/null").unwrap();
        assert!(attach(file.as_fd(), file.as_fd(), Access::Read).is_err());
        assert!(of(file.as_fd()).is_err());
    }
}
