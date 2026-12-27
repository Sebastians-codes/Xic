//! Memory shared with the host compositor: a `memfd` mapped into ours.

use std::io::{self, Seek};
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::os::unix::fs::FileExt;
use std::ptr::NonNull;

/// A new `memfd` of `bytes` zeros, not mapped.
pub fn anonymous(bytes: u64) -> io::Result<OwnedFd> {
    create(bytes, 0)
}

/// A `memfd` holding `contents` that nobody can shrink, grow or write any
/// more: safe to hand the same one to several processes, which map it.
pub fn sealed(contents: &[u8]) -> io::Result<OwnedFd> {
    let fd = create(contents.len() as u64, libc::MFD_ALLOW_SEALING)?;
    std::fs::File::from(fd.try_clone()?).write_all_at(contents, 0)?;
    let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE | libc::F_SEAL_SEAL;
    seal(&fd, seals)?;
    Ok(fd)
}

/// A `memfd` of `bytes` zeros that stays that long: whoever writes on past
/// its end is refused.
pub fn bounded(bytes: u64) -> io::Result<OwnedFd> {
    let fd = create(bytes, libc::MFD_ALLOW_SEALING)?;
    seal(&fd, libc::F_SEAL_SHRINK | libc::F_SEAL_GROW)?;
    Ok(fd)
}

fn seal(fd: &OwnedFd, seals: libc::c_int) -> io::Result<()> {
    // SAFETY: fcntl takes only the descriptor and the seals.
    match unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_ADD_SEALS, seals) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

fn create(bytes: u64, flags: libc::c_uint) -> io::Result<OwnedFd> {
    // SAFETY: the name is a NUL-terminated literal.
    let raw = unsafe { libc::memfd_create(c"xic".as_ptr(), libc::MFD_CLOEXEC | flags) };
    if raw < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `raw` is a descriptor we just created and nothing else owns.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let length = libc::off_t::try_from(bytes).map_err(io::Error::other)?;
    // SAFETY: ftruncate only takes the descriptor and a length.
    if unsafe { libc::ftruncate(fd.as_raw_fd(), length) } != 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(fd)
}

/// How long the file or dmabuf behind a descriptor is, if it says.
pub fn length(fd: BorrowedFd<'_>) -> Option<u64> {
    let mut file = std::fs::File::from(fd.try_clone_to_owned().ok()?);
    let found = file.metadata().ok()?;
    match found.is_file() {
        true => Some(found.len()),
        // A dmabuf only tells by seeking, which moves the offset it shares
        // with its owner; nothing reads a dmabuf by offset.
        false => file.seek(io::SeekFrom::End(0)).ok(),
    }
}

#[derive(Debug)]
pub struct Mapping {
    fd: OwnedFd,
    start: NonNull<u32>,
    /// Length in pixels.
    pixels: usize,
}

impl Mapping {
    /// Zeroed memory for `pixels` 32-bit pixels.
    pub fn new(pixels: usize) -> io::Result<Self> {
        let bytes = pixels
            .checked_mul(4)
            .filter(|&b| b > 0 && i32::try_from(b).is_ok())
            .ok_or_else(|| io::Error::other("impossible buffer size"))?;
        let fd = anonymous(bytes as u64)?;
        // SAFETY: a new shared mapping of a file of exactly `bytes` bytes; the
        // kernel chooses the address.
        let address = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd.as_raw_fd(),
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let start = NonNull::new(address.cast()).ok_or_else(|| io::Error::other("mapped null"))?;
        Ok(Mapping { fd, start, pixels })
    }

    /// Memory holding a copy of `words`. Written through the descriptor: the
    /// kernel then neither clears each page first nor is trapped into for it,
    /// which took most of the time for a picture of a monitor's size.
    pub fn holding(words: &[u32]) -> io::Result<Self> {
        let mapping = Self::new(words.len())?;
        // SAFETY: the bytes of `words`, any of which are valid as `u8`.
        let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr().cast(), words.len() * 4) };
        std::fs::File::from(mapping.share()?).write_all_at(bytes, 0)?;
        Ok(mapping)
    }

    /// A second descriptor of the memory, to hand to the other side.
    pub fn share(&self) -> io::Result<OwnedFd> {
        self.fd.try_clone()
    }

    /// Size in bytes.
    pub fn bytes(&self) -> usize {
        self.pixels * 4
    }

    pub fn words(&self) -> &[u32] {
        // SAFETY: as in `pixels`; nothing writes while this is borrowed.
        unsafe { std::slice::from_raw_parts(self.start.as_ptr(), self.pixels) }
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the mapping is `pixels` u32s long, page aligned and alive as
        // long as `self`, which is borrowed mutably. The other process only
        // reads buffers we are not writing.
        unsafe { std::slice::from_raw_parts_mut(self.start.as_ptr(), self.pixels) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: this is the mapping made in `new`, unmapped once.
        unsafe { libc::munmap(self.start.as_ptr().cast(), self.bytes()) };
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::FileExt;

    use super::*;

    #[test]
    fn what_is_written_is_visible_through_the_descriptor() {
        let mut mapping = Mapping::new(4).unwrap();
        mapping.pixels()[2] = 0x0102_0304;
        let file = std::fs::File::from(mapping.share().unwrap());
        let mut bytes = [0; 4];
        file.read_exact_at(&mut bytes, 8).unwrap();
        assert_eq!(u32::from_ne_bytes(bytes), 0x0102_0304);
        assert_eq!(mapping.bytes(), 16);
    }

    #[test]
    fn a_copy_is_held_both_mapped_and_through_the_descriptor() {
        let words = [0x0102_0304, 5, 6];
        let mapping = Mapping::holding(&words).unwrap();
        assert_eq!(mapping.words(), words);
        let mut bytes = [0; 4];
        let file = std::fs::File::from(mapping.share().unwrap());
        file.read_exact_at(&mut bytes, 4).unwrap();
        assert_eq!(u32::from_ne_bytes(bytes), 5);
    }

    #[test]
    fn rejects_empty_and_absurd_sizes() {
        assert!(Mapping::holding(&[]).is_err());
        assert!(Mapping::new(0).is_err());
        assert!(Mapping::new(usize::MAX / 2).is_err());
    }
}
