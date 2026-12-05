//! The virtual terminal we run on: switched to graphics, so that the console
//! draws nothing, with every switch away or back asked of us. And the way
//! back to a text console when we panic.
//!
//! The console keeps the keyboard, so the kernel's VT switching and `Ctrl+C`
//! work as on any terminal.

use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::sync::atomic::{AtomicI32, Ordering};

const KDSETMODE: u64 = 0x4b3a;
const KDGETMODE: u64 = 0x4b3b;
const KD_TEXT: libc::c_ulong = 0;
const KD_GRAPHICS: libc::c_ulong = 1;
const VT_SETMODE: u64 = 0x5602;
const VT_RELDISP: u64 = 0x5605;
const VT_AUTO: u8 = 0;
const VT_PROCESS: u8 = 1;
const VT_ACKACQ: libc::c_ulong = 2;
const KDGKBMODE: u64 = 0x4b44;
const KDSKBMODE: u64 = 0x4b45;
const K_UNICODE: libc::c_ulong = 3;
const K_OFF: libc::c_int = 4;

/// The signals that ask us to leave the terminal and say it is ours again.
const RELEASE: libc::c_int = libc::SIGUSR1;
const ACQUIRE: libc::c_int = libc::SIGUSR2;

#[repr(C)]
struct VtMode {
    mode: u8,
    waitv: u8,
    relsig: i16,
    acqsig: i16,
    frsig: i16,
}

/// What the handler writes to; -1 while there is none.
static ASKED: AtomicI32 = AtomicI32::new(-1);
/// What a panic has to undo; -1 where there is nothing.
static TERMINAL: AtomicI32 = AtomicI32::new(-1);
static CARD: AtomicI32 = AtomicI32::new(-1);

extern "C" fn on_switch(signal: libc::c_int) {
    // SAFETY: the location of this thread's errno, which what we interrupted
    // may be about to read.
    let errno = unsafe { *libc::__errno_location() };
    let byte = [u8::from(signal == ACQUIRE)];
    // SAFETY: `write` is async-signal-safe; the buffer is ours.
    unsafe { libc::write(ASKED.load(Ordering::SeqCst), byte.as_ptr().cast(), 1) };
    // SAFETY: as above.
    unsafe { *libc::__errno_location() = errno };
}

fn control(fd: RawFd, request: u64, value: libc::c_ulong) -> io::Result<()> {
    // SAFETY: these requests take a number.
    match unsafe { libc::ioctl(fd, request as _, value) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

fn switching(fd: RawFd, mode: u8) -> io::Result<()> {
    let signal = |s: libc::c_int| if mode == VT_PROCESS { s as i16 } else { 0 };
    let wanted = VtMode {
        mode,
        waitv: 0,
        relsig: signal(RELEASE),
        acqsig: signal(ACQUIRE),
        frsig: 0,
    };
    // SAFETY: the structure the request reads.
    match unsafe { libc::ioctl(fd, VT_SETMODE as _, &raw const wanted) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

/// Back to a console that draws text and switches by itself.
fn give_back(fd: RawFd) -> io::Result<()> {
    let auto = switching(fd, VT_AUTO);
    control(fd, KDSETMODE, KD_TEXT)?;
    auto
}

/// Turns the console's keyboard on again where it is off, as logind has it
/// while a session is controlled.
fn keyboard_back(fd: RawFd) -> io::Result<()> {
    let mut mode: libc::c_int = 0;
    // SAFETY: the request writes one int.
    if unsafe { libc::ioctl(fd, KDGKBMODE as _, &raw mut mode) } != 0 {
        return Err(io::Error::last_os_error());
    }
    match mode {
        K_OFF => control(fd, KDSKBMODE, K_UNICODE),
        _ => Ok(()),
    }
}

/// Gives the terminal of standard input back to the console: for whoever
/// cleans up after an xic that could not.
pub fn restore() -> io::Result<()> {
    let keyboard = keyboard_back(libc::STDIN_FILENO);
    give_back(libc::STDIN_FILENO)?;
    keyboard
}

/// What was asked since the last call, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Switch {
    Release,
    Acquire,
}

pub struct Terminal {
    fd: OwnedFd,
    asked: File,
    /// Kept for the handler to write to.
    _asking: OwnedFd,
}

impl Terminal {
    /// Takes the terminal on standard input, which has to be a virtual one.
    pub fn take() -> io::Result<Self> {
        let fd = io::stdin().as_fd().try_clone_to_owned()?;
        let mut mode: libc::c_int = 0;
        // SAFETY: the request writes one int.
        if unsafe { libc::ioctl(fd.as_raw_fd(), KDGETMODE as _, &raw mut mode) } != 0 {
            let why = "standard input is no virtual terminal: run from one";
            return Err(io::Error::other(why));
        }
        let mut ends = [0; 2];
        // SAFETY: room for the two descriptors.
        if unsafe { libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: two new descriptors that are ours.
        let (asked, asking) =
            unsafe { (OwnedFd::from_raw_fd(ends[0]), OwnedFd::from_raw_fd(ends[1])) };
        ASKED.store(asking.as_raw_fd(), Ordering::SeqCst);
        for signal in [RELEASE, ACQUIRE] {
            // SAFETY: sigaction is plain data; all zero is a valid empty value.
            let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
            action.sa_sigaction = on_switch as extern "C" fn(libc::c_int) as libc::sighandler_t;
            action.sa_flags = libc::SA_RESTART;
            // SAFETY: a complete action; the handler only does what one may.
            if unsafe { libc::sigaction(signal, &raw const action, std::ptr::null_mut()) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        TERMINAL.store(fd.as_raw_fd(), Ordering::SeqCst);
        let terminal = Terminal {
            fd,
            asked: File::from(asked),
            _asking: asking,
        };
        control(terminal.fd.as_raw_fd(), KDSETMODE, KD_GRAPHICS)?;
        switching(terminal.fd.as_raw_fd(), VT_PROCESS)?;
        Ok(terminal)
    }

    pub fn read(&self) -> io::Result<Option<Switch>> {
        let mut byte = [0];
        match (&self.asked).read(&mut byte) {
            Ok(1) => Ok(Some(match byte[0] {
                0 => Switch::Release,
                _ => Switch::Acquire,
            })),
            Ok(_) => Ok(None),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Lets the switch away happen.
    pub fn released(&self) -> io::Result<()> {
        control(self.fd.as_raw_fd(), VT_RELDISP, 1)
    }

    /// Says the switch back is seen.
    pub fn acquired(&self) -> io::Result<()> {
        control(self.fd.as_raw_fd(), VT_RELDISP, VT_ACKACQ)
    }
}

impl AsFd for Terminal {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.asked.as_fd()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        TERMINAL.store(-1, Ordering::SeqCst);
        // Nothing to do about a failure while going away; `xic vt-restore`
        // tries again.
        let _ = give_back(self.fd.as_raw_fd());
        for signal in [RELEASE, ACQUIRE] {
            // SAFETY: a signal we handled, now ignored: one still on its way
            // must not end us.
            unsafe { libc::signal(signal, libc::SIG_IGN) };
        }
        ASKED.store(-1, Ordering::SeqCst);
    }
}

/// The card to let go of in a panic; -1 for none.
pub fn mind_card(card: RawFd) {
    CARD.store(card, Ordering::SeqCst);
}

/// Gives up the display and the terminal, as far as they are taken.
fn emergency() {
    let card = CARD.swap(-1, Ordering::SeqCst);
    if card >= 0 {
        // SAFETY: a request without an argument; a closed descriptor refuses.
        unsafe { libc::ioctl(card, super::uapi::DROP_MASTER as _) };
    }
    // The console sets its own picture again only once no one else is the
    // display's master.
    let terminal = TERMINAL.swap(-1, Ordering::SeqCst);
    if terminal >= 0 {
        let _ = give_back(terminal);
    }
}

/// Has every panic give the display and the terminal back before it is told.
pub fn restore_on_panic() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        emergency();
        before(info);
    }));
}
