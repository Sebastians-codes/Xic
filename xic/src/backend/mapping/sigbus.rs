//! Reading memory a client can take away. Touching a page past the end of a
//! shrunk file raises `SIGBUS`; while a read is guarded, the handler puts
//! zero pages over the client's mapping, so the read finishes, and notes it.

use std::cell::Cell;
use std::io;
use std::sync::OnceLock;

thread_local! {
    /// The mapping being read: start and length; length 0 when none is.
    static GUARDED: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    static FAULTED: Cell<bool> = const { Cell::new(false) };
}

extern "C" fn on_bus_error(_: libc::c_int, info: *mut libc::siginfo_t, _: *mut libc::c_void) {
    // SAFETY: the kernel hands a SIGBUS handler a valid siginfo with an address.
    let address = unsafe { (*info).si_addr() } as usize;
    let (start, length) = GUARDED.get();
    if address.wrapping_sub(start) < length {
        // SAFETY: replaces exactly our own mapping of the client's file, which
        // stays mapped (now as zeros) until it is dropped.
        let at = unsafe {
            libc::mmap(
                start as *mut libc::c_void,
                length,
                libc::PROT_READ,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_FIXED,
                -1,
                0,
            )
        };
        if at != libc::MAP_FAILED {
            FAULTED.set(true);
            return;
        }
    }
    // Not ours: let it end the process as it would have.
    // SAFETY: restoring the default action is async-signal-safe.
    unsafe { libc::signal(libc::SIGBUS, libc::SIG_DFL) };
}

fn install() -> io::Result<()> {
    static INSTALLED: OnceLock<bool> = OnceLock::new();
    let installed = INSTALLED.get_or_init(|| {
        // SAFETY: sigaction is plain data; all zero is a valid empty value.
        let mut action: libc::sigaction = unsafe { std::mem::zeroed() };
        let handler: extern "C" fn(libc::c_int, *mut libc::siginfo_t, *mut libc::c_void) =
            on_bus_error;
        action.sa_sigaction = handler as usize;
        action.sa_flags = libc::SA_SIGINFO;
        // SAFETY: `action` is complete and outlives the call; the handler only
        // does async-signal-safe work.
        unsafe { libc::sigaction(libc::SIGBUS, &action, std::ptr::null_mut()) == 0 }
    });
    match installed {
        true => Ok(()),
        false => Err(io::Error::other("no SIGBUS handler")),
    }
}

/// Runs `read` over the mapping at `start`. False if memory was missing, in
/// which case the mapping holds zeros from now on and what was read is junk.
pub fn guarded(start: usize, length: usize, read: impl FnOnce()) -> io::Result<bool> {
    install()?;
    FAULTED.set(false);
    GUARDED.set((start, length));
    // The compiler must not move the read outside the guard.
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    read();
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    GUARDED.set((0, 0));
    Ok(!FAULTED.get())
}
