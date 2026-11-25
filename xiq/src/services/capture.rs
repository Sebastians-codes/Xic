//! Audio capture without a helper process: the default output's monitor,
//! mono s16le, through libpulse-simple — PipeWire's pulse server answers
//! it, and the library is loaded at run time (`dlopen`), so it's no build
//! or package dependency: without it, the visualizer just stays off.
//!
//! A thread blocks in `pa_simple_read` and writes each chunk into a pipe;
//! the main loop polls the pipe's read end like any other fd. Dropping that
//! end stops the thread (its next write fails) and closes the stream.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::fs::File;
use std::io::Write;
use std::os::fd::FromRawFd;
use std::sync::OnceLock;

#[repr(C)]
struct SampleSpec {
    format: c_int,
    rate: u32,
    channels: u8,
}

#[repr(C)]
struct BufferAttr {
    maxlength: u32,
    tlength: u32,
    prebuf: u32,
    minreq: u32,
    fragsize: u32,
}

type NewFn = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    c_int,
    *const c_char,
    *const c_char,
    *const SampleSpec,
    *const c_void,
    *const BufferAttr,
    *mut c_int,
) -> *mut c_void;
type ReadFn = unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_int) -> c_int;
type FreeFn = unsafe extern "C" fn(*mut c_void);

const PA_STREAM_RECORD: c_int = 2;
const PA_SAMPLE_S16LE: c_int = 3;

#[derive(Clone, Copy)]
struct Lib {
    new: NewFn,
    read: ReadFn,
    free: FreeFn,
}

/// libpulse-simple's three calls, loaded once (and never unloaded).
fn lib() -> Option<Lib> {
    static LIB: OnceLock<Option<Lib>> = OnceLock::new();
    *LIB.get_or_init(|| unsafe {
        let h = libc::dlopen(c"libpulse-simple.so.0".as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL);
        if h.is_null() {
            eprintln!("xiq: libpulse-simple not found; no audio visualizer");
            return None;
        }
        let sym = |n: &CStr| {
            let p = libc::dlsym(h, n.as_ptr());
            (!p.is_null()).then_some(p)
        };
        Some(Lib {
            new: std::mem::transmute::<*mut c_void, NewFn>(sym(c"pa_simple_new")?),
            read: std::mem::transmute::<*mut c_void, ReadFn>(sym(c"pa_simple_read")?),
            free: std::mem::transmute::<*mut c_void, FreeFn>(sym(c"pa_simple_free")?),
        })
    })
}

/// Start capturing at `rate` Hz in ~30 ms chunks; the pipe's read end
/// (non-blocking), or `None` without libpulse-simple.
pub fn spawn(rate: u32) -> Option<File> {
    let lib = lib()?;
    let mut fds = [0; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return None;
    }
    unsafe {
        libc::fcntl(fds[0], libc::F_SETFL, libc::fcntl(fds[0], libc::F_GETFL) | libc::O_NONBLOCK);
    }
    let (r, w) = unsafe { (File::from_raw_fd(fds[0]), File::from_raw_fd(fds[1])) };
    std::thread::Builder::new().name("xiq-audio".into()).spawn(move || capture(lib, rate, w)).ok()?;
    Some(r)
}

fn capture(lib: Lib, rate: u32, mut out: File) {
    let spec = SampleSpec { format: PA_SAMPLE_S16LE, rate, channels: 1 };
    // ~30 ms per read (the server sends fragments this size): low latency
    // for the bars without waking the main loop more than needed.
    let frag = (rate / 1000 * 30 * 2) as usize;
    let attr = BufferAttr { maxlength: u32::MAX, tlength: u32::MAX, prebuf: u32::MAX, minreq: u32::MAX, fragsize: frag as u32 };
    let mut err: c_int = 0;
    let s = unsafe {
        (lib.new)(
            std::ptr::null(),
            c"xiq".as_ptr(),
            PA_STREAM_RECORD,
            c"@DEFAULT_MONITOR@".as_ptr(),
            c"level meter".as_ptr(),
            &spec,
            std::ptr::null(),
            &attr,
            &mut err,
        )
    };
    if s.is_null() {
        eprintln!("xiq: audio capture: can't connect to the sound server ({err})");
        return; // dropping `out` closes the pipe: the reader sees EOF
    }
    let mut buf = vec![0u8; frag];
    loop {
        if unsafe { (lib.read)(s, buf.as_mut_ptr().cast(), buf.len(), &mut err) } < 0 {
            eprintln!("xiq: audio capture: read failed ({err})");
            break;
        }
        // Fails once the reader is gone (EPIPE; Rust ignores SIGPIPE).
        if out.write_all(&buf).is_err() {
            break;
        }
    }
    unsafe { (lib.free)(s) };
}

#[cfg(test)]
mod tests {
    /// `cargo test capture_streams -- --ignored`: a second of the default
    /// output's monitor arrives through the pipe (needs a sound server).
    #[test]
    #[ignore]
    fn capture_streams() {
        use std::io::Read;
        let mut r = super::spawn(16_000).expect("libpulse-simple");
        let (mut got, mut buf) = (0usize, [0u8; 4096]);
        let t = std::time::Instant::now();
        while t.elapsed() < std::time::Duration::from_secs(1) {
            match r.read(&mut buf) {
                Ok(0) => panic!("capture ended"),
                Ok(n) => got += n,
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
        // 16 kHz s16 mono = 32000 B/s; allow for start-up.
        assert!(got > 16_000, "only {got} bytes in 1 s");
    }
}
