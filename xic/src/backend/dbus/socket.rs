//! The bus's socket: bytes with the descriptors passed beside them
//! (`SCM_RIGHTS`), and waiting for it with a limit.

use std::collections::VecDeque;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd, RawFd};
use std::time::Instant;

/// The most descriptors one read or write carries.
const MOST: usize = 16;

/// Room for a control message holding `MOST` descriptors, aligned as the
/// kernel wants it.
#[repr(C, align(8))]
struct Control([u8; 128]);

fn header(data: &mut libc::iovec, control: &mut Control) -> libc::msghdr {
    // SAFETY: plain data; all zero is a valid empty header.
    let mut header: libc::msghdr = unsafe { std::mem::zeroed() };
    header.msg_iov = data;
    header.msg_iovlen = 1;
    header.msg_control = control.0.as_mut_ptr().cast();
    header.msg_controllen = control.0.len() as _;
    header
}

/// Sends some of `bytes`, with `descriptors` beside them.
pub fn send(socket: BorrowedFd<'_>, bytes: &[u8], descriptors: &[RawFd]) -> io::Result<usize> {
    let mut control = Control([0; 128]);
    let mut data = libc::iovec {
        iov_base: bytes.as_ptr().cast_mut().cast(),
        iov_len: bytes.len(),
    };
    let mut header = header(&mut data, &mut control);
    header.msg_controllen = 0;
    let count = descriptors.len().min(MOST);
    if count > 0 {
        let size = (count * size_of::<RawFd>()) as u32;
        // SAFETY: the control buffer holds `MOST` descriptors, so the header
        // and `count` of them lie within it.
        unsafe {
            header.msg_controllen = libc::CMSG_SPACE(size) as _;
            let message = libc::CMSG_FIRSTHDR(&header);
            (*message).cmsg_level = libc::SOL_SOCKET;
            (*message).cmsg_type = libc::SCM_RIGHTS;
            (*message).cmsg_len = libc::CMSG_LEN(size) as _;
            let to = libc::CMSG_DATA(message).cast::<RawFd>();
            std::ptr::copy_nonoverlapping(descriptors.as_ptr(), to, count);
        }
    }
    // SAFETY: the header points at live buffers of the lengths it says.
    let sent = unsafe { libc::sendmsg(socket.as_raw_fd(), &header, libc::MSG_NOSIGNAL) };
    usize::try_from(sent).map_err(|_| io::Error::last_os_error())
}

/// Reads some bytes, and the descriptors that came with them.
pub fn receive(
    socket: BorrowedFd<'_>,
    into: &mut [u8],
    descriptors: &mut VecDeque<OwnedFd>,
) -> io::Result<usize> {
    let mut control = Control([0; 128]);
    let mut data = libc::iovec {
        iov_base: into.as_mut_ptr().cast(),
        iov_len: into.len(),
    };
    let mut header = header(&mut data, &mut control);
    let flags = libc::MSG_CMSG_CLOEXEC;
    // SAFETY: the header points at live buffers of the lengths it says.
    let read = unsafe { libc::recvmsg(socket.as_raw_fd(), &mut header, flags) };
    let read = usize::try_from(read).map_err(|_| io::Error::last_os_error())?;
    // SAFETY: the kernel filled the control buffer as the header says, and
    // each descriptor in it is new and ours alone.
    unsafe {
        let mut message = libc::CMSG_FIRSTHDR(&header);
        while !message.is_null() {
            if (*message).cmsg_level == libc::SOL_SOCKET && (*message).cmsg_type == libc::SCM_RIGHTS
            {
                let from = libc::CMSG_DATA(message).cast::<RawFd>();
                let bytes = (*message).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                for at in 0..bytes / size_of::<RawFd>() {
                    let fd = from.add(at).read_unaligned();
                    descriptors.push_back(OwnedFd::from_raw_fd(fd));
                }
            }
            message = libc::CMSG_NXTHDR(&header, message);
        }
    }
    match header.msg_flags & libc::MSG_CTRUNC {
        0 => Ok(read),
        _ => Err(io::Error::other("more descriptors came than we take")),
    }
}

/// Waits until `socket` can be read, or written if `writing`, but not past
/// `deadline`.
pub fn wait(socket: BorrowedFd<'_>, writing: bool, deadline: Instant) -> io::Result<()> {
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "the bus is silent"));
        }
        let mut polled = libc::pollfd {
            fd: socket.as_raw_fd(),
            events: if writing { libc::POLLOUT } else { libc::POLLIN },
            revents: 0,
        };
        let limit = i32::try_from(left.as_millis()).unwrap_or(i32::MAX).max(1);
        // SAFETY: one `pollfd`, living across the call.
        match unsafe { libc::poll(&mut polled, 1, limit) } {
            0 => {}
            1.. => return Ok(()),
            _ => {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            }
        }
    }
}
