//! The kernel's fences on dmabufs: how work on a shared buffer is told to
//! whoever else uses it without anyone waiting on the CPU. A fence is a
//! `sync_file`, readable once the work is done.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};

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
struct ImportSyncFile {
    flags: u32,
    fd: i32,
}

/// Adds `fence` to a dmabuf: whoever synchronizes with the buffer implicitly,
/// or asks it for its fences, waits for it. Fails on kernels before 6.0.
pub fn attach(dmabuf: BorrowedFd<'_>, fence: BorrowedFd<'_>, access: Access) -> io::Result<()> {
    let argument = ImportSyncFile {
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
    fn rejects_a_descriptor_that_is_no_dmabuf() {
        let file = std::fs::File::open("/dev/null").unwrap();
        assert!(attach(file.as_fd(), file.as_fd(), Access::Read).is_err());
    }
}
