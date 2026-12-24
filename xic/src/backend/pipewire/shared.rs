//! A piece of memory shared with PipeWire's server, mapped to be read and
//! written as words.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::ptr::NonNull;
use std::sync::atomic::AtomicU32;

use pipewire::event::Area;
use pipewire::words::Words;

use crate::backend::shm;

#[derive(Debug)]
pub struct Shared {
    /// The start of the mapping, on a page.
    at: NonNull<libc::c_void>,
    mapped: usize,
    /// Where in it the words begin, and how many there are.
    start: usize,
    count: usize,
}

// SAFETY: a mapping is the process's, not a thread's: it is unmapped once, by
// whoever has it last, and all access to it is atomic.
unsafe impl Send for Shared {}

fn page() -> usize {
    // SAFETY: asks for a constant of the system.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    usize::try_from(size).unwrap_or(4096)
}

impl Shared {
    /// Maps `area` of `memory`, which must hold all of it.
    pub fn map(memory: BorrowedFd<'_>, area: Area) -> io::Result<Self> {
        let (offset, size) = (area.offset as usize, area.size as usize);
        let end = offset as u64 + size as u64;
        let held = shm::length(memory).unwrap_or(0);
        if size < 4 || !offset.is_multiple_of(8) || end > held {
            return Err(io::Error::other("a piece of memory that is not there"));
        }
        let start = offset % page();
        let mapped = start + size;
        // SAFETY: a new mapping at an address the kernel chooses touches no
        // memory we already use.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                mapped,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                memory.as_raw_fd(),
                (offset - start) as libc::off_t,
            )
        };
        match NonNull::new(at) {
            Some(at) if at.as_ptr() != libc::MAP_FAILED => Ok(Shared {
                at,
                mapped,
                start,
                count: size / 4,
            }),
            _ => Err(io::Error::last_os_error()),
        }
    }

    pub fn words(&self) -> Words<'_> {
        self.words_from(0, self.count * 4)
    }

    /// `bytes` of them from `from`; none where that leaves the area.
    pub fn words_from(&self, from: usize, bytes: usize) -> Words<'_> {
        let end = from.checked_add(bytes);
        let inside = end.is_some_and(|end| end <= self.count * 4);
        if !inside || !from.is_multiple_of(4) {
            return Words::new(&[]);
        }
        // SAFETY: inside the mapping, which lives as long as `self`; its
        // start is on a page and the offset a multiple of four, so words are
        // aligned. All access is atomic, whoever else writes.
        let words = unsafe {
            let first = self.at.as_ptr().cast::<u8>().add(self.start + from);
            std::slice::from_raw_parts(first.cast::<AtomicU32>(), bytes / 4)
        };
        Words::new(words)
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        // SAFETY: our mapping, unmapped once; every slice of it borrows us.
        unsafe { libc::munmap(self.at.as_ptr(), self.mapped) };
    }
}

/// A signal between nodes, as the server makes them.
#[cfg(test)]
pub fn eventfd() -> io::Result<std::os::fd::OwnedFd> {
    use std::os::fd::FromRawFd;
    // SAFETY: no pointers; a new descriptor that is ours alone if it is one.
    unsafe {
        match libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) {
            -1 => Err(io::Error::last_os_error()),
            fd => Ok(std::os::fd::OwnedFd::from_raw_fd(fd)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::AsFd;

    use super::*;

    fn area(offset: u32, size: u32) -> Area {
        Area {
            memory: 1,
            offset,
            size,
        }
    }

    #[test]
    fn two_mappings_of_one_piece_see_the_same_words() {
        let memory = shm::anonymous(3 * 4096).unwrap();
        // Off a page's start, and over its end.
        let one = Shared::map(memory.as_fd(), area(4096 - 16, 64)).unwrap();
        let other = Shared::map(memory.as_fd(), area(4096, 48)).unwrap();
        one.words().set(16, 7);
        assert_eq!(other.words().get(0), 7);
        assert_eq!(one.words_from(16, 8).get(0), 7);
        assert_eq!(one.words_from(60, 8).bytes(), 0);
    }

    #[test]
    fn rejects_a_piece_past_the_memory_s_end_or_off_its_words() {
        let memory = shm::anonymous(4096).unwrap();
        for (offset, size) in [(0, 4097), (4096, 8), (4, 8), (0, 0), (u32::MAX - 7, 64)] {
            assert!(Shared::map(memory.as_fd(), area(offset, size)).is_err());
        }
        assert!(Shared::map(memory.as_fd(), area(4088, 8)).is_ok());
    }
}
