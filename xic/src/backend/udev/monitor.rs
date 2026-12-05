//! The netlink socket udevd tells of devices on. udevd's messages, not the
//! kernel's own: logind learns of a device from udevd, so only once udevd has
//! done with it can it be taken. A message counts only from root.

use std::io;
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd};

use crate::devices::uevent::{self, Uevent};

/// The multicast groups of `NETLINK_KOBJECT_UEVENT`.
const UDEVD: u32 = 2;
/// The longest message udevd sends.
const LONGEST: usize = 8192;

#[derive(Debug)]
pub struct Monitor {
    socket: OwnedFd,
}

fn done(result: i32) -> io::Result<()> {
    match result {
        0.. => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

impl Monitor {
    pub fn new() -> io::Result<Monitor> {
        let kind = libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
        // SAFETY: no memory involved.
        let fd = unsafe { libc::socket(libc::AF_NETLINK, kind, libc::NETLINK_KOBJECT_UEVENT) };
        done(fd)?;
        // SAFETY: a descriptor the kernel just gave us.
        let socket = unsafe { OwnedFd::from_raw_fd(fd) };
        let one: libc::c_int = 1;
        // SAFETY: plain data; all zero is a valid empty address.
        let mut address: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
        address.nl_family = libc::AF_NETLINK as libc::sa_family_t;
        address.nl_groups = UDEVD;
        // SAFETY: both pointers are to values of the sizes given, living
        // across the calls.
        unsafe {
            done(libc::setsockopt(
                fd,
                libc::SOL_SOCKET,
                libc::SO_PASSCRED,
                (&raw const one).cast(),
                size_of_val(&one) as libc::socklen_t,
            ))?;
            done(libc::bind(
                fd,
                (&raw const address).cast(),
                size_of_val(&address) as libc::socklen_t,
            ))?;
        }
        Ok(Monitor { socket })
    }

    /// The next message there is, without waiting.
    pub fn next(&self) -> io::Result<Option<Uevent>> {
        loop {
            let mut message = [0u8; LONGEST];
            let Some((length, sender)) = self.receive(&mut message)? else {
                return Ok(None);
            };
            let found = trusted(sender).then(|| uevent::parse(&message[..length]));
            if let Some(event) = found.flatten() {
                return Ok(Some(event));
            }
        }
    }

    /// One datagram, and the user it came from.
    fn receive(&self, into: &mut [u8]) -> io::Result<Option<(usize, Option<u32>)>> {
        #[repr(C, align(8))]
        struct Control([u8; 64]);
        let mut control = Control([0; 64]);
        let mut data = libc::iovec {
            iov_base: into.as_mut_ptr().cast(),
            iov_len: into.len(),
        };
        // SAFETY: plain data; all zero is a valid empty header.
        let mut header: libc::msghdr = unsafe { std::mem::zeroed() };
        header.msg_iov = &mut data;
        header.msg_iovlen = 1;
        header.msg_control = control.0.as_mut_ptr().cast();
        header.msg_controllen = control.0.len() as _;
        // SAFETY: the header points at live buffers of the lengths it says.
        let read = unsafe { libc::recvmsg(self.socket.as_raw_fd(), &mut header, 0) };
        let Ok(read) = usize::try_from(read) else {
            let error = io::Error::last_os_error();
            return match error.kind() {
                io::ErrorKind::WouldBlock => Ok(None),
                _ => Err(error),
            };
        };
        let mut sender = None;
        // SAFETY: the kernel filled the control buffer as the header says.
        unsafe {
            let message = libc::CMSG_FIRSTHDR(&header);
            if !message.is_null()
                && (*message).cmsg_level == libc::SOL_SOCKET
                && (*message).cmsg_type == libc::SCM_CREDENTIALS
            {
                let credentials = libc::CMSG_DATA(message).cast::<libc::ucred>();
                sender = Some(credentials.read_unaligned().uid);
            }
        }
        // One cut short says nothing reliable.
        let whole = header.msg_flags & (libc::MSG_TRUNC | libc::MSG_CTRUNC) == 0;
        Ok(Some((if whole { read } else { 0 }, sender)))
    }
}

/// Whether a message of this sender counts: anyone may send us one.
fn trusted(sender: Option<u32>) -> bool {
    sender == Some(0)
}

impl AsFd for Monitor {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_messages_of_root() {
        assert!(trusted(Some(0)));
    }

    #[test]
    fn rejects_messages_of_others_and_of_nobody_known() {
        assert!(!trusted(Some(1000)) && !trusted(None));
    }

    #[test]
    fn the_socket_opens_without_privileges_and_never_waits() {
        let monitor = Monitor::new().unwrap();
        while monitor.next().unwrap().is_some() {}
    }
}
