//! DRM synchronization objects: timelines whose points stand for fences, as
//! clients that synchronize explicitly name them. Used through a render node;
//! nothing here ever waits.

use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, BorrowedFd, FromRawFd, OwnedFd};
use std::path::PathBuf;
use std::rc::Rc;

use super::drm_node::DrmNode;

const GET_CAP: libc::Ioctl = 0xC010_640C;
const CREATE: libc::Ioctl = 0xC008_64BF;
const DESTROY: libc::Ioctl = 0xC008_64C0;
const HANDLE_TO_FD: libc::Ioctl = 0xC018_64C1;
const FD_TO_HANDLE: libc::Ioctl = 0xC018_64C2;
const TIMELINE_WAIT: libc::Ioctl = 0xC030_64CA;
const TRANSFER: libc::Ioctl = 0xC020_64CC;
const TIMELINE_SIGNAL: libc::Ioctl = 0xC018_64CD;
const EVENTFD: libc::Ioctl = 0xC018_64CF;

const CAP_TIMELINE: u64 = 0x14;
const IMPORT_SYNC_FILE: u32 = 1;
/// A point nothing is to signal yet is waited for like any other.
const WAIT_FOR_SUBMIT: u32 = 2;

#[repr(C)]
#[derive(Default)]
struct Capability {
    capability: u64,
    value: u64,
}

#[repr(C)]
#[derive(Default)]
struct Named {
    handle: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Default)]
struct Handle {
    handle: u32,
    flags: u32,
    fd: i32,
    pad: u32,
    point: u64,
}

#[repr(C)]
#[derive(Default)]
struct Wait {
    handles: u64,
    points: u64,
    timeout: i64,
    count: u32,
    flags: u32,
    first: u32,
    pad: u32,
    deadline: u64,
}

#[repr(C)]
#[derive(Default)]
struct Transfer {
    source: u32,
    target: u32,
    source_point: u64,
    target_point: u64,
    flags: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct Signal {
    handles: u64,
    points: u64,
    count: u32,
    flags: u32,
}

#[repr(C)]
#[derive(Default)]
struct Notify {
    handle: u32,
    flags: u32,
    point: u64,
    fd: i32,
    pad: u32,
}

/// A render node that does timelines.
#[derive(Debug)]
pub struct Device {
    node: File,
    /// A plain synchronization object fences pass through on their way into
    /// a timeline.
    scratch: u32,
}

/// Runs `request` on a structure of the layout it names.
///
/// # Safety
/// `argument` must be what `request` reads and writes, with any addresses in
/// it valid for the call.
unsafe fn control<T>(fd: &File, request: libc::Ioctl, argument: &mut T) -> io::Result<()> {
    // SAFETY: the caller's.
    match unsafe { libc::ioctl(fd.as_raw_fd(), request, std::ptr::from_mut(argument)) } {
        0 => Ok(()),
        _ => Err(io::Error::last_os_error()),
    }
}

impl Device {
    /// The render node `node`, if it can do what timelines take.
    pub fn open(node: DrmNode) -> io::Result<Rc<Self>> {
        let path = PathBuf::from(format!("/dev/dri/renderD{}", node.minor));
        if DrmNode::of(&path)? != node {
            return Err(io::Error::other(format!(
                "{node} is not {}",
                path.display()
            )));
        }
        let file = File::options().read(true).write(true).open(path)?;
        let mut asked = Capability {
            capability: CAP_TIMELINE,
            value: 0,
        };
        // SAFETY: the structure of `DRM_IOCTL_GET_CAP`.
        unsafe { control(&file, GET_CAP, &mut asked)? };
        if asked.value == 0 {
            return Err(io::Error::other("the GPU has no synchronization timelines"));
        }
        let mut device = Device {
            node: file,
            scratch: 0,
        };
        device.scratch = device.create_handle()?;
        Ok(Rc::new(device))
    }

    fn create_handle(&self) -> io::Result<u32> {
        let mut made = Named::default();
        // SAFETY: the structure of `DRM_IOCTL_SYNCOBJ_CREATE`.
        unsafe { control(&self.node, CREATE, &mut made)? };
        Ok(made.handle)
    }

    fn destroy(&self, handle: u32) {
        let mut gone = Named { handle, flags: 0 };
        // SAFETY: the structure of `DRM_IOCTL_SYNCOBJ_DESTROY`. Nothing is
        // to be done about a failure.
        let _ = unsafe { control(&self.node, DESTROY, &mut gone) };
    }

    /// A new timeline of our own.
    pub fn create(self: &Rc<Self>) -> io::Result<Timeline> {
        Ok(Timeline {
            handle: self.create_handle()?,
            device: Rc::clone(self),
        })
    }

    /// The timeline behind a descriptor someone shared.
    pub fn import(self: &Rc<Self>, fd: BorrowedFd<'_>) -> io::Result<Timeline> {
        let mut found = Handle {
            fd: fd.as_raw_fd(),
            ..Handle::default()
        };
        // SAFETY: the structure of `DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE`.
        unsafe { control(&self.node, FD_TO_HANDLE, &mut found)? };
        Ok(Timeline {
            handle: found.handle,
            device: Rc::clone(self),
        })
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        self.destroy(self.scratch);
    }
}

#[derive(Debug)]
pub struct Timeline {
    device: Rc<Device>,
    handle: u32,
}

impl Drop for Timeline {
    fn drop(&mut self) {
        self.device.destroy(self.handle);
    }
}

impl Timeline {
    /// A descriptor of the timeline, to share it.
    pub fn share(&self) -> io::Result<OwnedFd> {
        let mut shared = Handle {
            handle: self.handle,
            ..Handle::default()
        };
        // SAFETY: the structure of `DRM_IOCTL_SYNCOBJ_HANDLE_TO_FD`.
        unsafe { control(&self.device.node, HANDLE_TO_FD, &mut shared)? };
        // SAFETY: a new descriptor that is ours.
        Ok(unsafe { OwnedFd::from_raw_fd(shared.fd) })
    }

    /// Whether the fence of `point` has signalled.
    pub fn reached(&self, point: u64) -> io::Result<bool> {
        let (handle, point) = (self.handle, point);
        let mut wait = Wait {
            handles: std::ptr::from_ref(&handle) as u64,
            points: std::ptr::from_ref(&point) as u64,
            count: 1,
            flags: WAIT_FOR_SUBMIT,
            ..Wait::default()
        };
        // SAFETY: the structure of `DRM_IOCTL_SYNCOBJ_TIMELINE_WAIT`, naming
        // one handle and point that live across the call; a timeout of 0 has
        // passed, so it only looks.
        match unsafe { control(&self.device.node, TIMELINE_WAIT, &mut wait) } {
            Ok(()) => Ok(true),
            Err(e) if e.raw_os_error() == Some(libc::ETIME) => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// A descriptor that turns readable when `point` has signalled.
    pub fn watch(&self, point: u64) -> io::Result<OwnedFd> {
        // SAFETY: no addresses are passed.
        let raw = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a new descriptor that is ours.
        let event = unsafe { OwnedFd::from_raw_fd(raw) };
        let mut notify = Notify {
            handle: self.handle,
            point,
            fd: raw,
            ..Notify::default()
        };
        // SAFETY: the structure of `DRM_IOCTL_SYNCOBJ_EVENTFD`.
        unsafe { control(&self.device.node, EVENTFD, &mut notify)? };
        Ok(event)
    }

    /// Signals `point` now.
    pub fn signal(&self, point: u64) -> io::Result<()> {
        let (handle, point) = (self.handle, point);
        let mut signal = Signal {
            handles: std::ptr::from_ref(&handle) as u64,
            points: std::ptr::from_ref(&point) as u64,
            count: 1,
            flags: 0,
        };
        // SAFETY: the structure of `DRM_IOCTL_SYNCOBJ_TIMELINE_SIGNAL`,
        // naming one handle and point that live across the call.
        unsafe { control(&self.device.node, TIMELINE_SIGNAL, &mut signal) }
    }

    /// Has `point` signal when the `sync_file` `fence` does.
    pub fn signal_after(&self, point: u64, fence: BorrowedFd<'_>) -> io::Result<()> {
        let device = &self.device;
        let mut into = Handle {
            handle: device.scratch,
            flags: IMPORT_SYNC_FILE,
            fd: fence.as_raw_fd(),
            ..Handle::default()
        };
        // SAFETY: the structure of `DRM_IOCTL_SYNCOBJ_FD_TO_HANDLE`.
        unsafe { control(&device.node, FD_TO_HANDLE, &mut into)? };
        let mut moved = Transfer {
            source: device.scratch,
            target: self.handle,
            target_point: point,
            ..Transfer::default()
        };
        // SAFETY: the structure of `DRM_IOCTL_SYNCOBJ_TRANSFER`.
        unsafe { control(&device.node, TRANSFER, &mut moved) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_node_that_is_not_there() {
        let node = DrmNode { major: 1, minor: 3 };
        assert!(Device::open(node).is_err());
    }
}
