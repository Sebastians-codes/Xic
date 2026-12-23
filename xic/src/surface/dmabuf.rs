//! Dmabuf buffers: what a client's `zwp_linux_buffer_params_v1` collects and
//! the checks before it becomes a buffer. Pure; the server measures the
//! descriptors.

use std::io;
use std::ops::Deref;
use std::os::fd::OwnedFd;
use std::sync::Arc;

use crate::render::vulkan::ahead::Import;

/// DRM fourccs offered: the shm formats and their red-first twins.
pub const ARGB: u32 = 0x3432_5241;
pub const XRGB: u32 = 0x3432_5258;
pub const ABGR: u32 = 0x3432_4241;
pub const XBGR: u32 = 0x3432_4258;
pub const FOURCCS: [u32; 4] = [ARGB, XRGB, ABGR, XBGR];

/// The linear modifier: rows one after another.
const LINEAR: u64 = 0;
pub const MOST_PLANES: usize = 4;
/// The most planes one client may have the server hold, in params and buffers:
/// each is a descriptor of ours, which every client shares.
pub const MAX_PLANES_HELD: usize = 1024;

/// What counts a client's planes, or its imports made ahead: each holds a
/// clone of the client's. The import thread may drop the last of a plane's.
pub type Counted = Arc<()>;

/// A plane's descriptor, on its client's account until it is closed, by
/// whichever thread.
#[derive(Debug)]
pub struct Descriptor {
    // Closed first: fields drop in order.
    fd: OwnedFd,
    counted: Counted,
}

impl Descriptor {
    pub fn new(fd: OwnedFd, counted: &Counted) -> Self {
        let counted = Arc::clone(counted);
        Descriptor { fd, counted }
    }

    /// Another of the same dmabuf, on the same account.
    pub fn duplicate(&self) -> io::Result<Self> {
        Ok(Self::new(self.fd.try_clone()?, &self.counted))
    }
}

/// One on nobody's account.
impl From<OwnedFd> for Descriptor {
    fn from(fd: OwnedFd) -> Self {
        Self::new(fd, &Counted::default())
    }
}

impl Deref for Descriptor {
    type Target = OwnedFd;

    fn deref(&self) -> &OwnedFd {
        &self.fd
    }
}

/// The widest or highest buffer taken.
const MOST_SIDE: i32 = 1 << 16;

/// A format and modifier the renderer samples, and its memory planes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offered {
    pub fourcc: u32,
    pub modifier: u64,
    pub planes: u32,
    /// It can draw into such a buffer too, as a capture asks.
    pub drawable: bool,
}

#[derive(Debug)]
pub struct Plane {
    /// Shared with its import, which closes it last.
    pub fd: Arc<Descriptor>,
    pub offset: u32,
    pub stride: u32,
}

/// An import begun with its buffer.
#[derive(Debug)]
pub struct Early {
    pub import: Arc<Import>,
    pub counted: Counted,
}

/// A buffer made from params.
#[derive(Debug)]
pub struct Dmabuf {
    /// Tells buffers apart for as long as the server runs.
    pub serial: u64,
    pub width: i32,
    pub height: i32,
    pub fourcc: u32,
    pub modifier: u64,
    pub planes: Vec<Plane>,
    /// Its import, if that was begun with it.
    pub early: Option<Early>,
}

impl Dmabuf {
    /// Whether its alpha does not count.
    pub fn opaque(&self) -> bool {
        self.fourcc == XRGB || self.fourcc == XBGR
    }
}

/// Why params are refused. All but `Flags` are protocol errors.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    AlreadyUsed,
    PlaneIndex,
    PlaneSet,
    Incomplete,
    Format,
    Dimensions,
    OutOfBounds,
    /// Flipped or interlaced buffers: the import fails, no more.
    Flags,
}

#[derive(Debug, Default)]
pub struct Params {
    planes: [Option<(Plane, u64)>; MOST_PLANES],
    used: bool,
}

impl Params {
    pub fn add(&mut self, index: u32, plane: Plane, modifier: u64) -> Result<(), Refusal> {
        if self.used {
            return Err(Refusal::AlreadyUsed);
        }
        let slot = self.planes.get_mut(index as usize);
        let slot = slot.ok_or(Refusal::PlaneIndex)?;
        if slot.is_some() {
            return Err(Refusal::PlaneSet);
        }
        *slot = Some((plane, modifier));
        Ok(())
    }

    /// Makes the buffer, if the params describe one that `offered` allows and
    /// whose planes lie inside their descriptors, as `length` measures them.
    /// The params are used up either way.
    pub fn take(
        &mut self,
        serial: u64,
        (width, height): (i32, i32),
        fourcc: u32,
        flags: u32,
        offered: &[Offered],
        mut length: impl FnMut(&OwnedFd) -> Option<u64>,
    ) -> Result<Dmabuf, Refusal> {
        if self.used {
            return Err(Refusal::AlreadyUsed);
        }
        self.used = true;
        let planes = std::mem::take(&mut self.planes);
        if !(1..=MOST_SIDE).contains(&width) || !(1..=MOST_SIDE).contains(&height) {
            return Err(Refusal::Dimensions);
        }
        let modifier = planes[0].as_ref().ok_or(Refusal::Incomplete)?.1;
        if planes.iter().flatten().any(|p| p.1 != modifier) {
            return Err(Refusal::Format);
        }
        let found = offered
            .iter()
            .find(|o| o.fourcc == fourcc && o.modifier == modifier);
        let wanted = found.ok_or(Refusal::Format)?.planes as usize;
        let given = planes.iter().flatten().count();
        if given != wanted || planes.iter().take(wanted).any(Option::is_none) {
            return Err(Refusal::Incomplete);
        }
        let planes: Vec<Plane> = planes.into_iter().flatten().map(|p| p.0).collect();
        for (index, plane) in planes.iter().enumerate() {
            inside(plane, index, modifier, (width, height), length(&plane.fd))?;
        }
        if flags != 0 {
            return Err(Refusal::Flags);
        }
        Ok(Dmabuf {
            serial,
            width,
            height,
            fourcc,
            modifier,
            planes,
            early: None,
        })
    }
}

/// Whether a plane lies within its descriptor. Only linear layouts say how
/// much of it they take; for others the driver knows.
fn inside(
    plane: &Plane,
    index: usize,
    modifier: u64,
    (width, height): (i32, i32),
    length: Option<u64>,
) -> Result<(), Refusal> {
    let length = length.ok_or(Refusal::OutOfBounds)?;
    let (offset, stride) = (u64::from(plane.offset), u64::from(plane.stride));
    let rows = match modifier == LINEAR && index == 0 {
        true => {
            if stride < u64::from(width.unsigned_abs()) * 4 {
                return Err(Refusal::OutOfBounds);
            }
            u64::from(height.unsigned_abs())
        }
        false => 1,
    };
    // At most 2^32 + 2^32 * 2^16: no overflow.
    match stride > 0 && offset + stride * rows <= length {
        true => Ok(()),
        false => Err(Refusal::OutOfBounds),
    }
}

#[cfg(test)]
mod tests;
