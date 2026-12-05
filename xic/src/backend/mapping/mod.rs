//! A client's shared memory, mapped read-only. A client can shrink its file
//! at any time, so it is only read through [`Mapping::read`], which survives
//! that: files sealed against shrinking are copied directly, others under a
//! `SIGBUS` guard.

use std::cell::Cell;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::{FileExt, MetadataExt};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};

mod sigbus;

/// Names a mapping's pages: anew each time they may have moved.
static SERIAL: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
pub struct Mapping {
    file: File,
    serial: u64,
    at: NonNull<libc::c_void>,
    length: usize,
    /// The file can never shrink.
    sealed: bool,
    /// It did once; the mapping holds zeros since.
    lost: Cell<bool>,
}

/// The client shrank its file: the pixels are gone.
#[derive(Debug, PartialEq, Eq)]
pub struct Truncated;

fn sealed(file: &File) -> bool {
    // SAFETY: F_GET_SEALS takes no argument and only reads the descriptor.
    let seals = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GET_SEALS) };
    seals >= 0 && seals & libc::F_SEAL_SHRINK != 0
}

/// The file must really hold `length` bytes, which must not be zero.
fn holds(file: &File, length: usize) -> io::Result<()> {
    match length > 0 && file.metadata()?.len() >= length as u64 {
        true => Ok(()),
        false => Err(io::ErrorKind::InvalidInput.into()),
    }
}

fn checked(at: *mut libc::c_void) -> io::Result<NonNull<libc::c_void>> {
    match NonNull::new(at) {
        Some(at) if at.as_ptr() != libc::MAP_FAILED => Ok(at),
        _ => Err(io::Error::last_os_error()),
    }
}

impl Mapping {
    pub fn new(fd: OwnedFd, length: usize) -> io::Result<Self> {
        let file = File::from(fd);
        holds(&file, length)?;
        // SAFETY: a new mapping at an address the kernel chooses touches no
        // memory we already use.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                length,
                libc::PROT_READ,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        Ok(Mapping {
            at: checked(at)?,
            serial: SERIAL.fetch_add(1, Ordering::Relaxed),
            sealed: sealed(&file),
            lost: Cell::new(false),
            file,
            length,
        })
    }

    pub fn length(&self) -> usize {
        self.length
    }

    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn file(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }

    /// Whether the file has memory behind all of what is mapped. A device
    /// that takes the pages in would otherwise make the kernel fill every
    /// hole.
    pub fn is_whole(&self) -> bool {
        let held = |m: std::fs::Metadata| m.blocks().saturating_mul(512);
        self.file
            .metadata()
            .is_ok_and(|m| held(m) >= self.length as u64)
    }

    pub fn is_sealed(&self) -> bool {
        self.sealed
    }

    /// Copies the bytes from `offset` into `to`. The range must lie inside
    /// the mapping.
    pub fn read(&self, offset: usize, to: &mut [u8]) -> Result<(), Truncated> {
        let end = offset
            .checked_add(to.len())
            .filter(|&end| end <= self.length);
        if end.is_none() || self.lost.get() {
            return Err(Truncated);
        }
        let start = self.at.as_ptr() as usize;
        let mut copy = || {
            // SAFETY: the source range lies inside our mapping, and `to` is our
            // own memory. The client may write meanwhile: any bytes will do.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    (start + offset) as *const u8,
                    to.as_mut_ptr(),
                    to.len(),
                );
            }
        };
        if self.sealed {
            copy();
            return Ok(());
        }
        match sigbus::guarded(start, self.length, copy) {
            Ok(true) => Ok(()),
            _ => {
                self.lost.set(true);
                Err(Truncated)
            }
        }
    }

    /// [`Mapping::read`] into words: pixels, in the machine's byte order.
    pub fn read_words(&self, offset: usize, to: &mut [u32]) -> Result<(), Truncated> {
        let length = size_of_val(to);
        // SAFETY: any bytes make valid words, and `length` is the words' size.
        let bytes = unsafe { std::slice::from_raw_parts_mut(to.as_mut_ptr().cast::<u8>(), length) };
        self.read(offset, bytes)
    }

    /// Writes pixels into the file from `offset`, through the descriptor: our
    /// mapping stays read-only, and a client that shrank its file meanwhile
    /// costs no signal.
    pub fn write_words(&self, offset: usize, from: &[u32]) -> io::Result<()> {
        let length = size_of_val(from);
        let end = offset.checked_add(length);
        if end.is_none_or(|end| end > self.length) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        // SAFETY: words are bytes, and `length` is their size.
        let bytes = unsafe { std::slice::from_raw_parts(from.as_ptr().cast::<u8>(), length) };
        self.file.write_all_at(bytes, offset as u64)
    }

    /// Maps `length` bytes instead, possibly elsewhere.
    pub fn resize(&mut self, length: usize) -> io::Result<()> {
        holds(&self.file, length)?;
        if self.lost.get() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        // SAFETY: `at` and `self.length` describe our own mapping, and no
        // pointer into it outlives this borrow.
        let at =
            unsafe { libc::mremap(self.at.as_ptr(), self.length, length, libc::MREMAP_MAYMOVE) };
        self.at = checked(at)?;
        self.serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        self.length = length;
        Ok(())
    }
}

/// A mapping of a sealed file for a device to read: writable, as importing
/// it into a GPU asks, and never written by us.
#[derive(Debug)]
pub struct Pinned {
    at: NonNull<libc::c_void>,
    length: usize,
}

impl Pinned {
    /// `file` must be sealed against shrinking and hold `length` bytes.
    pub fn new(file: BorrowedFd<'_>, length: usize) -> io::Result<Self> {
        // SAFETY: a new mapping at an address the kernel chooses touches no
        // memory we already use.
        let at = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                length,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                file.as_raw_fd(),
                0,
            )
        };
        Ok(Pinned {
            at: checked(at)?,
            length,
        })
    }

    /// Where it is mapped, page aligned.
    pub fn at(&self) -> *const libc::c_void {
        self.at.as_ptr()
    }
}

impl Drop for Pinned {
    fn drop(&mut self) {
        // SAFETY: our own mapping, unmapped once.
        unsafe { libc::munmap(self.at.as_ptr(), self.length) };
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: our own mapping, unmapped once.
        unsafe { libc::munmap(self.at.as_ptr(), self.length) };
    }
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::os::fd::FromRawFd;
    use std::os::unix::fs::FileExt;

    use super::*;

    fn file(name: &str, length: u64) -> OwnedFd {
        let dir = crate::scratch::Scratch::beside_the_tests(name);
        let path = dir.join("file");
        let mut options = OpenOptions::new();
        let file = options.read(true).write(true).create(true).truncate(true);
        let file = file.open(&path).unwrap();
        file.set_len(length).unwrap();
        file.into()
    }

    #[test]
    fn accepts_a_file_that_holds_the_length_and_grows_with_it() {
        let mut mapping = Mapping::new(file("map-a", 8192), 4096).unwrap();
        mapping.resize(8192).unwrap();
        assert_eq!(mapping.length(), 8192);
    }

    #[test]
    fn reads_what_the_file_holds_and_survives_it_shrinking() {
        let fd = file("map-e", 8192);
        let shared = File::from(fd.try_clone().unwrap());
        shared.write_all_at(b"pixels", 4096).unwrap();
        let mapping = Mapping::new(fd, 8192).unwrap();
        assert!(!mapping.is_sealed());
        let mut read = [0; 6];
        assert_eq!(mapping.read(4096, &mut read), Ok(()));
        assert_eq!(&read, b"pixels");
        shared.set_len(0).unwrap();
        assert_eq!(mapping.read(4096, &mut read), Err(Truncated));
        assert_eq!(mapping.read(0, &mut read), Err(Truncated), "for good");
    }

    #[test]
    fn a_file_sealed_against_shrinking_is_read_directly() {
        let flags = libc::MFD_CLOEXEC | libc::MFD_ALLOW_SEALING;
        // SAFETY: the name is a NUL-terminated literal.
        let raw = unsafe { libc::memfd_create(c"sealed".as_ptr(), flags) };
        assert!(raw >= 0);
        // SAFETY: a descriptor just created and owned by nothing else.
        let file = File::from(unsafe { OwnedFd::from_raw_fd(raw) });
        file.set_len(4096).unwrap();
        // SAFETY: adds a seal to our own descriptor.
        let sealed = unsafe { libc::fcntl(raw, libc::F_ADD_SEALS, libc::F_SEAL_SHRINK) };
        assert_eq!(sealed, 0);
        assert!(file.set_len(0).is_err(), "the kernel refuses to shrink it");
        let mapping = Mapping::new(file.try_clone().unwrap().into(), 4096).unwrap();
        assert!(mapping.is_sealed());
        assert_eq!(mapping.read(4092, &mut [0; 4]), Ok(()));
    }

    #[test]
    fn rejects_reads_outside_the_mapping() {
        let mapping = Mapping::new(file("map-f", 64), 64).unwrap();
        assert_eq!(mapping.read(60, &mut [0; 5]), Err(Truncated));
        assert_eq!(mapping.read(usize::MAX, &mut [0; 1]), Err(Truncated));
    }

    #[test]
    fn rejects_zero_and_more_than_the_file_holds() {
        assert!(Mapping::new(file("map-b", 64), 0).is_err());
        assert!(Mapping::new(file("map-c", 64), 65).is_err());
        let mut mapping = Mapping::new(file("map-d", 64), 64).unwrap();
        assert!(mapping.resize(65).is_err());
        assert_eq!(mapping.length(), 64);
    }
}
