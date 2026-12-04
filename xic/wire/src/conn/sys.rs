//! `sendmsg` and `recvmsg` with `SCM_RIGHTS`: the only unsafe code in `wire`.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};

use super::FDS_PER_SEND;

const FD_SIZE: usize = size_of::<RawFd>();

/// Room for the control message of `FDS_PER_SEND` descriptors, aligned for
/// `cmsghdr`.
#[repr(C, align(8))]
struct Control([u8; 256]);

fn control_space(fds: usize) -> usize {
    // SAFETY: CMSG_SPACE only computes a size.
    unsafe { libc::CMSG_SPACE((fds * FD_SIZE) as u32) as usize }
}

/// A `msghdr` over one buffer and `control_length` bytes of `control`.
fn header(data: &mut libc::iovec, control: &mut Control, control_length: usize) -> libc::msghdr {
    assert!(control_length <= control.0.len());
    // SAFETY: msghdr is plain data, and all zero is a valid empty value.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = data;
    message.msg_iovlen = 1;
    if control_length > 0 {
        message.msg_control = control.0.as_mut_ptr().cast();
        message.msg_controllen = control_length as _;
    }
    message
}

/// Repeats a call that a signal interrupted.
fn retry(mut call: impl FnMut() -> isize) -> io::Result<usize> {
    loop {
        if let Ok(length) = usize::try_from(call()) {
            return Ok(length);
        }
        let error = io::Error::last_os_error();
        if error.kind() != io::ErrorKind::Interrupted {
            return Err(error);
        }
    }
}

/// Sends some of `bytes`, and with them all of `fds` (at most
/// `FDS_PER_SEND`). Returns how many bytes went.
pub fn send(socket: BorrowedFd<'_>, bytes: &[u8], fds: &[RawFd]) -> io::Result<usize> {
    assert!(fds.len() <= FDS_PER_SEND);
    let mut data = libc::iovec {
        iov_base: bytes.as_ptr().cast_mut().cast(),
        iov_len: bytes.len(),
    };
    let mut control = Control([0; 256]);
    let length = if fds.is_empty() {
        0
    } else {
        control_space(fds.len())
    };
    let message = header(&mut data, &mut control, length);
    if !fds.is_empty() {
        // SAFETY: the control buffer is aligned and `length` bytes long,
        // which holds one header and `fds.len()` descriptors.
        unsafe {
            let first = libc::CMSG_FIRSTHDR(&message);
            (*first).cmsg_level = libc::SOL_SOCKET;
            (*first).cmsg_type = libc::SCM_RIGHTS;
            (*first).cmsg_len = libc::CMSG_LEN((fds.len() * FD_SIZE) as u32) as _;
            let to = libc::CMSG_DATA(first).cast::<RawFd>();
            std::ptr::copy_nonoverlapping(fds.as_ptr(), to, fds.len());
        }
    }
    // SAFETY: `message` points at `data` and `control`, which live across the
    // call; sendmsg does not write through the buffer pointer.
    retry(|| unsafe { libc::sendmsg(socket.as_raw_fd(), &message, libc::MSG_NOSIGNAL) })
}

/// The process id of the peer, as the kernel recorded it at connect time.
pub fn peer_pid(socket: BorrowedFd<'_>) -> io::Result<i32> {
    let mut peer = libc::ucred {
        pid: 0,
        uid: 0,
        gid: 0,
    };
    let mut length = size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: `peer` is writable for `length` bytes, and both outlive the call.
    let result = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&raw mut peer).cast(),
            &raw mut length,
        )
    };
    if result == 0 {
        Ok(peer.pid)
    } else {
        Err(io::Error::last_os_error())
    }
}

pub struct Received {
    pub length: usize,
    /// Descriptors were lost because there were too many for one read.
    pub truncated: bool,
}

/// Reads into `buffer`, appending any descriptors, close-on-exec, to `fds`.
pub fn receive(
    socket: BorrowedFd<'_>,
    buffer: &mut [u8],
    fds: &mut VecDeque<OwnedFd>,
) -> io::Result<Received> {
    let mut data = libc::iovec {
        iov_base: buffer.as_mut_ptr().cast(),
        iov_len: buffer.len(),
    };
    let mut control = Control([0; 256]);
    let mut message = header(&mut data, &mut control, control_space(FDS_PER_SEND));
    let flags = libc::MSG_CMSG_CLOEXEC | libc::MSG_DONTWAIT;
    // SAFETY: `message` points at `data` and `control`, both writable for the
    // lengths given and alive across the call.
    let length = retry(|| unsafe { libc::recvmsg(socket.as_raw_fd(), &mut message, flags) })?;
    take_fds(&message, fds);
    Ok(Received {
        length,
        truncated: message.msg_flags & libc::MSG_CTRUNC != 0,
    })
}

/// Takes ownership of every descriptor in a received message.
fn take_fds(message: &libc::msghdr, fds: &mut VecDeque<OwnedFd>) {
    // SAFETY: the kernel filled `msg_control` and set `msg_controllen`, and
    // the CMSG macros stay within it.
    let mut next = unsafe { libc::CMSG_FIRSTHDR(message) };
    while !next.is_null() {
        // SAFETY: a non-null result points at a complete header.
        let found = unsafe { &*next };
        if found.cmsg_level == libc::SOL_SOCKET && found.cmsg_type == libc::SCM_RIGHTS {
            // SAFETY: CMSG_LEN only computes a size.
            let empty = unsafe { libc::CMSG_LEN(0) } as usize;
            let count = (found.cmsg_len as usize).saturating_sub(empty) / FD_SIZE;
            // SAFETY: the header says `count` descriptors follow it.
            let from = unsafe { libc::CMSG_DATA(next) }.cast::<RawFd>();
            for index in 0..count {
                // SAFETY: `index` is in range, the data may be unaligned, and
                // each descriptor is new to this process and owned by no one.
                let fd = unsafe { OwnedFd::from_raw_fd(from.add(index).read_unaligned()) };
                fds.push_back(fd);
            }
        }
        // SAFETY: `next` is a header of `message`.
        next = unsafe { libc::CMSG_NXTHDR(message, next) };
    }
}
