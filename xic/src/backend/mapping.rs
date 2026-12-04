//! A client's shared memory, mapped read-only. A client can shrink its file
//! afterwards, so whoever reads the pixels must be ready for `SIGBUS`;
//! nothing reads them yet.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::ptr::NonNull;

#[derive(Debug)]
pub struct Mapping {
    file: File,
    at: NonNull<libc::c_void>,
    length: usize,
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
            file,
            length,
        })
    }

    pub fn length(&self) -> usize {
        self.length
    }

    /// Maps `length` bytes instead, possibly elsewhere.
    pub fn resize(&mut self, length: usize) -> io::Result<()> {
        holds(&self.file, length)?;
        // SAFETY: `at` and `self.length` describe our own mapping, and no
        // pointer into it outlives this borrow.
        let at =
            unsafe { libc::mremap(self.at.as_ptr(), self.length, length, libc::MREMAP_MAYMOVE) };
        self.at = checked(at)?;
        self.length = length;
        Ok(())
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

    use super::*;

    fn file(name: &str, length: u64) -> OwnedFd {
        let path = std::env::current_exe().unwrap().with_extension(name);
        let mut options = OpenOptions::new();
        let file = options.read(true).write(true).create(true).truncate(true);
        let file = file.open(&path).unwrap();
        std::fs::remove_file(path).unwrap();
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
    fn rejects_zero_and_more_than_the_file_holds() {
        assert!(Mapping::new(file("map-b", 64), 0).is_err());
        assert!(Mapping::new(file("map-c", 64), 65).is_err());
        let mut mapping = Mapping::new(file("map-d", 64), 64).unwrap();
        assert!(mapping.resize(65).is_err());
        assert_eq!(mapping.length(), 64);
    }
}
