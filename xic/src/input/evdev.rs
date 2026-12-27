//! The edge to evdev: a device's descriptor (from logind), its events read
//! without blocking, stamped on `CLOCK_MONOTONIC`, and a touchpad's range
//! and resolution. What the events mean is `devices.rs`.

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::time::Duration;

use super::codes::*;
use super::held::{Held, SLOTS, Touch};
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

/// `_IOR('E', number, size bytes)`.
const fn reads(number: u16, size: usize) -> libc::c_ulong {
    (2 << 30) | ((size as libc::c_ulong) << 16) | (0x45 << 8) | number as libc::c_ulong
}

/// `_IOR('E', 0x40 + axis, struct input_absinfo)`.
fn eviocgabs(axis: u16) -> libc::c_ulong {
    reads(0x40 + axis, std::mem::size_of::<libc::input_absinfo>())
}

/// Which keys are down, a bit for each.
const EVIOCGKEY: libc::c_ulong = reads(0x18, std::mem::size_of::<Keys>());
/// One axis of every touch: `struct input_mt_request_layout`, the axis's
/// code and then a value for each slot.
const EVIOCGMTSLOTS: libc::c_ulong = reads(0x0a, std::mem::size_of::<Slots>());

type Keys = [u8; super::held::KEY_BYTES];
type Slots = [i32; 1 + SLOTS];

/// The lights of a keyboard that say what is locked.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Lights {
    pub num: bool,
    pub caps: bool,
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

    /// What it has down and touching it now, a touchpad's touches included.
    /// Its key events not yet read are gone after this: all it holds is here.
    pub fn held(&self) -> io::Result<Held> {
        let mut held = Held::default();
        // SAFETY: EVIOCGKEY writes at most the bytes its number names, the
        // size of `keys`, which lives for the call.
        let done = unsafe { libc::ioctl(self.fd.as_raw_fd(), EVIOCGKEY, &mut held.keys) };
        if done < 0 {
            return Err(io::Error::last_os_error());
        }
        let touches = self.slots(ABS_MT_TRACKING_ID);
        if let Some(ids) = touches {
            let axis = |axis| self.slots(axis).unwrap_or_default();
            let (x, y) = (axis(ABS_MT_POSITION_X), axis(ABS_MT_POSITION_Y));
            let tools = axis(ABS_MT_TOOL_TYPE);
            held.touches = std::array::from_fn(|i| {
                (ids[i] >= 0).then_some(Touch {
                    id: ids[i],
                    at: [x[i], y[i]],
                    palm: tools[i] == MT_TOOL_PALM,
                })
            });
            let slot = self.axis(ABS_MT_SLOT).map_or(0, |slot| slot.value);
            held.slot = usize::try_from(slot).unwrap_or(SLOTS);
        }
        Ok(held)
    }

    /// An axis of each touch; `None` for a device that has none.
    fn slots(&self, axis: u16) -> Option<[i32; SLOTS]> {
        // A device with fewer slots leaves the rest: no touch, for the ids.
        let mut values: Slots = [-1; 1 + SLOTS];
        values[0] = i32::from(axis);
        // SAFETY: EVIOCGMTSLOTS reads the code and writes at most the values
        // its number has room for, all within `values`, which lives for the
        // call.
        let done = unsafe { libc::ioctl(self.fd.as_raw_fd(), EVIOCGMTSLOTS, &mut values) };
        let [_, slots @ ..] = values;
        (done >= 0).then_some(slots)
    }

    /// Has a keyboard's lights show these; the kernel passes over one that it
    /// has not. While xic reads the keyboards nobody else does this.
    pub fn light(&self, lights: Lights) -> io::Result<()> {
        let events = [
            (EV_LED, LED_NUML, lights.num),
            (EV_LED, LED_CAPSL, lights.caps),
            (EV_SYN, SYN_REPORT, false),
        ];
        let mut bytes = [0; 3 * EVENT];
        for (event, (kind, code, on)) in bytes.as_chunks_mut::<EVENT>().0.iter_mut().zip(events) {
            event[16..18].copy_from_slice(&kind.to_ne_bytes());
            event[18..20].copy_from_slice(&code.to_ne_bytes());
            event[20..24].copy_from_slice(&i32::from(on).to_ne_bytes());
        }
        // SAFETY: the kernel reads at most `bytes.len()` bytes of `bytes`,
        // which lives for the call.
        let wrote = unsafe { libc::write(self.fd.as_raw_fd(), bytes.as_ptr().cast(), bytes.len()) };
        match wrote {
            0.. => Ok(()),
            _ => Err(io::Error::last_os_error()),
        }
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
    fn the_requests_are_the_kernels() {
        // EVIOCGABS(ABS_MT_POSITION_X), as linux/input.h makes it.
        assert_eq!(eviocgabs(ABS_MT_POSITION_X), 0x8018_4575);
        assert_eq!(EVIOCSCLOCKID, 0x4004_45a0);
        // EVIOCGKEY(96) and EVIOCGMTSLOTS(24).
        assert_eq!(EVIOCGKEY, 0x8060_4518);
        assert_eq!(EVIOCGMTSLOTS, 0x8018_450a);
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
