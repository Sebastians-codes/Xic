//! The edge to evdev: a device's descriptor (from logind), its events read
//! without blocking, stamped on `CLOCK_MONOTONIC`, and a touchpad's range
//! and resolution. What the events mean is `devices.rs`.

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::time::Duration;

use super::codes::*;
use super::touchpad::Geometry;
use crate::log::Level;

/// One `struct input_event` on a 64-bit kernel: a `timeval`, then type, code
/// and value.
const EVENT: usize = 24;
const _: () = assert!(std::mem::size_of::<libc::input_event>() == EVENT);
/// Read at most this many at once.
const BATCH: usize = 64;

/// `_IOW('E', 0xa0, int)`: which clock stamps the events.
const EVIOCSCLOCKID: libc::c_ulong = (1 << 30) | (4 << 16) | (0x45 << 8) | 0xa0;

/// `_IOR('E', 0x40 + axis, struct input_absinfo)`.
fn eviocgabs(axis: u16) -> libc::c_ulong {
    let size = std::mem::size_of::<libc::input_absinfo>() as libc::c_ulong;
    (2 << 30) | (size << 16) | (0x45 << 8) | (0x40 + libc::c_ulong::from(axis))
}

#[derive(Debug)]
pub struct Evdev {
    fd: OwnedFd,
    buffer: Box<[u8; EVENT * BATCH]>,
}

impl AsFd for Evdev {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

/// One event out of the bytes the kernel wrote.
fn decode(bytes: &[u8]) -> Option<Raw> {
    let word = |at: usize| -> Option<i64> {
        Some(i64::from_ne_bytes(bytes.get(at..at + 8)?.try_into().ok()?))
    };
    let half = |at: usize| -> Option<u16> {
        Some(u16::from_ne_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
    };
    let (seconds, micros) = (word(0)?, word(8)?);
    let value = i32::from_ne_bytes(bytes.get(20..24)?.try_into().ok()?);
    let time = Duration::from_secs(u64::try_from(seconds).ok()?)
        + Duration::from_micros(u64::try_from(micros).ok()?);
    Some(Raw {
        time,
        kind: half(16)?,
        code: half(18)?,
        value,
    })
}

impl Evdev {
    /// Reads from `fd`, never blocking, with its events on the monotonic
    /// clock (the loop's and the clients').
    pub fn new(fd: OwnedFd) -> io::Result<Evdev> {
        let raw = fd.as_raw_fd();
        // SAFETY: `raw` is an open descriptor we own; F_GETFL/F_SETFL take
        // and give flags only.
        let flags = unsafe { libc::fcntl(raw, libc::F_GETFL) };
        // SAFETY: as above.
        if flags < 0 || unsafe { libc::fcntl(raw, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let clock: libc::c_int = libc::CLOCK_MONOTONIC;
        // SAFETY: EVIOCSCLOCKID reads one int from the pointer, which lives
        // on our stack for the call.
        if unsafe { libc::ioctl(raw, EVIOCSCLOCKID, &clock) } < 0 {
            // Not an event device (a test's), or an old kernel: read it as
            // it is, with its times on the wall clock.
            let error = io::Error::last_os_error();
            crate::log!(Level::Warn, "input times stay on the wall clock: {error}");
        }
        Ok(Evdev {
            fd,
            buffer: Box::new([0; EVENT * BATCH]),
        })
    }

    fn axis(&self, axis: u16) -> Option<libc::input_absinfo> {
        let mut info = libc::input_absinfo {
            value: 0,
            minimum: 0,
            maximum: 0,
            fuzz: 0,
            flat: 0,
            resolution: 0,
        };
        // SAFETY: EVIOCGABS writes one input_absinfo into `info`, which is
        // exactly that struct and lives for the call.
        let done = unsafe { libc::ioctl(self.fd.as_raw_fd(), eviocgabs(axis), &mut info) };
        (done >= 0).then_some(info)
    }

    /// A touchpad's range and resolution, by its touches' axes.
    pub fn geometry(&self) -> Option<Geometry> {
        let (x, y) = (self.axis(ABS_MT_POSITION_X)?, self.axis(ABS_MT_POSITION_Y)?);
        Some(Geometry {
            min: [x.minimum, y.minimum],
            max: [x.maximum, y.maximum],
            resolution: [x.resolution, y.resolution],
        })
    }

    /// Appends what the device has said since; `false` once it is gone.
    pub fn read(&mut self, into: &mut Vec<Raw>) -> io::Result<bool> {
        loop {
            let buffer = &mut self.buffer[..];
            // SAFETY: the kernel writes at most `buffer.len()` bytes into it.
            let read = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    buffer.as_mut_ptr().cast(),
                    buffer.len(),
                )
            };
            if read < 0 {
                let error = io::Error::last_os_error();
                return match error.raw_os_error() {
                    Some(libc::EAGAIN) => Ok(true),
                    Some(libc::EINTR) => continue,
                    // Unplugged, or taken back by logind.
                    Some(libc::ENODEV) => Ok(false),
                    _ => Err(error),
                };
            }
            if read == 0 {
                return Ok(false);
            }
            let bytes = &self.buffer[..read as usize];
            into.extend(
                bytes
                    .as_chunks::<EVENT>()
                    .0
                    .iter()
                    .filter_map(|e| decode(e)),
            );
            if (read as usize) < self.buffer.len() {
                return Ok(true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_an_event_as_the_kernel_writes_it() {
        let mut bytes = Vec::new();
        bytes.extend(12_i64.to_ne_bytes());
        bytes.extend(345_i64.to_ne_bytes());
        bytes.extend(EV_KEY.to_ne_bytes());
        bytes.extend(30_u16.to_ne_bytes());
        bytes.extend(1_i32.to_ne_bytes());
        let raw = decode(&bytes).unwrap();
        assert_eq!(raw.time, Duration::from_micros(12_000_345));
        assert_eq!((raw.kind, raw.code, raw.value), (EV_KEY, 30, 1));
        assert_eq!(decode(&bytes[..20]), None);
    }

    #[test]
    fn the_absinfo_request_is_the_kernels() {
        // EVIOCGABS(ABS_MT_POSITION_X), as linux/input.h makes it.
        assert_eq!(eviocgabs(ABS_MT_POSITION_X), 0x8018_4575);
        assert_eq!(EVIOCSCLOCKID, 0x4004_45a0);
    }

    #[test]
    fn reads_what_is_written_into_it_and_says_when_it_is_gone() {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let mut bytes = Vec::new();
        for value in [1_i32, 0] {
            bytes.extend(1_i64.to_ne_bytes());
            bytes.extend(0_i64.to_ne_bytes());
            bytes.extend(EV_KEY.to_ne_bytes());
            bytes.extend(30_u16.to_ne_bytes());
            bytes.extend(value.to_ne_bytes());
        }
        std::io::Write::write_all(&mut &theirs, &bytes).unwrap();
        // Not an event device: the clock cannot be set, so build it bare.
        let fd = OwnedFd::from(ours);
        let raw = fd.as_raw_fd();
        // SAFETY: as in `new`.
        unsafe { libc::fcntl(raw, libc::F_SETFL, libc::O_NONBLOCK) };
        let mut device = Evdev {
            fd,
            buffer: Box::new([0; EVENT * BATCH]),
        };
        let mut got = Vec::new();
        assert!(device.read(&mut got).unwrap());
        assert_eq!(got.iter().map(|r| r.value).collect::<Vec<_>>(), [1, 0]);
        // Not dropped: a process another test starts can hold it open a while.
        theirs.shutdown(std::net::Shutdown::Write).unwrap();
        assert!(!device.read(&mut got).unwrap());
    }
}
