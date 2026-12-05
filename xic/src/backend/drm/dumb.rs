//! A small buffer of the kernel's own, written by the CPU and scanned out as
//! it is: what a cursor plane shows. Every display driver takes one.

use std::io;
use std::os::fd::{AsFd, AsRawFd};
use std::ptr::NonNull;

use super::card::Card;
use super::uapi::{self, ioctl};

/// `AR24`: premultiplied alpha over whatever lies under.
pub const ARGB8888: u32 = u32::from_le_bytes(*b"AR24");

pub struct Dumb {
    handle: u32,
    pub framebuffer: u32,
    memory: NonNull<u8>,
    length: usize,
    /// Bytes from one row to the next.
    pitch: usize,
    width: usize,
}

impl Dumb {
    /// A buffer of `width` by `height` pixels of `format`, four bytes each,
    /// all of them zero, with its framebuffer.
    pub fn new(card: &Card, (width, height): (u32, u32), format: u32) -> io::Result<Self> {
        let mut made = uapi::CreateDumb {
            width,
            height,
            bpp: 32,
            ..uapi::CreateDumb::default()
        };
        // SAFETY: no pointers.
        unsafe { ioctl(card.as_fd(), &mut made) }?;
        Self::ready(card, &made, format).inspect_err(|_| destroy(card, made.handle))
    }

    fn ready(card: &Card, made: &uapi::CreateDumb, format: u32) -> io::Result<Self> {
        let mut map = uapi::MapDumb {
            handle: made.handle,
            ..uapi::MapDumb::default()
        };
        // SAFETY: no pointers.
        unsafe { ioctl(card.as_fd(), &mut map) }?;
        let length = usize::try_from(made.size).map_err(io::Error::other)?;
        let (pitch, width) = (made.pitch as usize, made.width as usize);
        if pitch < width * 4 || length < pitch * made.height as usize {
            return Err(io::Error::other("a dumb buffer too small for its size"));
        }
        let offset = libc::off_t::try_from(map.offset).map_err(io::Error::other)?;
        let (access, shared) = (libc::PROT_WRITE, libc::MAP_SHARED);
        // SAFETY: a new mapping of the card's, at the offset it named.
        let memory = unsafe {
            let fd = card.as_fd().as_raw_fd();
            libc::mmap(std::ptr::null_mut(), length, access, shared, fd, offset)
        };
        let memory = match memory {
            libc::MAP_FAILED => return Err(io::Error::last_os_error()),
            mapped => NonNull::new(mapped.cast::<u8>()).ok_or_else(io::Error::last_os_error)?,
        };
        let mut fb = uapi::AddFb {
            width: made.width,
            height: made.height,
            pixel_format: format,
            handles: [made.handle, 0, 0, 0],
            pitches: [made.pitch, 0, 0, 0],
            ..uapi::AddFb::default()
        };
        // SAFETY: no pointers.
        if let Err(error) = unsafe { ioctl(card.as_fd(), &mut fb) } {
            unmap(memory, length);
            return Err(error);
        }
        Ok(Dumb {
            handle: made.handle,
            framebuffer: fb.fb_id,
            memory,
            length,
            pitch,
            width,
        })
    }

    /// Fills it with `pixels`, row after row of its width; it must not be on
    /// screen.
    pub fn write(&mut self, pixels: &[u32]) {
        for (at, row) in pixels.chunks_exact(self.width).enumerate() {
            let start = at * self.pitch;
            if start + self.width * 4 > self.length {
                return;
            }
            // SAFETY: the row lies inside the mapping, as just checked, and
            // `row` holds its width.
            unsafe {
                let to = self.memory.as_ptr().add(start);
                std::ptr::copy_nonoverlapping(row.as_ptr().cast::<u8>(), to, self.width * 4);
            }
        }
    }

    /// Lets it go, but not off a screen showing it: the framebuffer stays
    /// there until replaced.
    pub fn leave(self, card: &Card) {
        // Nothing to do about a failure: closing the card frees it.
        let _ = card.close_framebuffer(self.framebuffer);
        unmap(self.memory, self.length);
        destroy(card, self.handle);
    }

    /// Lets it and its framebuffer go.
    pub fn remove(self, card: &Card) {
        // Nothing to do about a failure: closing the card frees it.
        let _ = card.remove_framebuffer(self.framebuffer);
        unmap(self.memory, self.length);
        destroy(card, self.handle);
    }
}

fn unmap(memory: NonNull<u8>, length: usize) {
    // SAFETY: a mapping of this length that nothing refers to any more.
    unsafe { libc::munmap(memory.as_ptr().cast(), length) };
}

fn destroy(card: &Card, handle: u32) {
    let mut gone = uapi::DestroyDumb { handle };
    // Nothing to do about a failure: closing the card frees it.
    // SAFETY: no pointers.
    let _ = unsafe { ioctl(card.as_fd(), &mut gone) };
}
