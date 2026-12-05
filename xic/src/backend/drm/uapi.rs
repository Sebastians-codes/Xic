//! The kernel's DRM structures and ioctl numbers we use, as in `drm.h` and
//! `drm_mode.h`.

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};

/// Which way an ioctl's structure travels.
const WRITE: u64 = 1;
const READ: u64 = 2;

const fn number(direction: u64, nr: u64, size: usize) -> u64 {
    direction << 30 | (size as u64) << 16 | (b'd' as u64) << 8 | nr
}

/// A structure and the request that takes it.
pub trait Request: Sized {
    const NUMBER: u64;
}

macro_rules! requests {
    ($($name:ident = $direction:expr, $nr:expr;)*) => {$(
        impl Request for $name {
            const NUMBER: u64 = number($direction, $nr, size_of::<$name>());
        }
    )*};
}

/// Does `T`'s ioctl, again when a signal or the kernel asks.
///
/// # Safety
/// Every pointer in `value` must be null or point to as many elements as the
/// request is told of, writable where the kernel writes.
pub unsafe fn ioctl<T: Request>(fd: BorrowedFd<'_>, value: &mut T) -> io::Result<()> {
    loop {
        // SAFETY: the number carries the structure's size; the pointers in it
        // are the caller's promise.
        let done = unsafe { libc::ioctl(fd.as_raw_fd(), T::NUMBER as _, &raw mut *value) };
        if done >= 0 {
            return Ok(());
        }
        let error = io::Error::last_os_error();
        if !matches!(error.raw_os_error(), Some(libc::EINTR | libc::EAGAIN)) {
            return Err(error);
        }
    }
}

pub const SET_MASTER: u64 = number(0, 0x1e, 0);
pub const DROP_MASTER: u64 = number(0, 0x1f, 0);

pub const CAP_CURSOR_WIDTH: u64 = 8;
pub const CAP_CURSOR_HEIGHT: u64 = 9;

pub const CLIENT_CAP_UNIVERSAL_PLANES: u64 = 2;
pub const CLIENT_CAP_ATOMIC: u64 = 3;

pub const OBJECT_CRTC: u32 = 0xcccc_cccc;
pub const OBJECT_CONNECTOR: u32 = 0xc0c0_c0c0;
pub const OBJECT_PLANE: u32 = 0xeeee_eeee;

pub const PAGE_FLIP_EVENT: u32 = 0x01;
pub const PAGE_FLIP_ASYNC: u32 = 0x02;
/// Whether atomic flips may be asked to tear.
pub const CAP_ATOMIC_ASYNC_PAGE_FLIP: u64 = 0x15;
pub const ATOMIC_TEST_ONLY: u32 = 0x0100;
pub const ATOMIC_NONBLOCK: u32 = 0x0200;
pub const ATOMIC_ALLOW_MODESET: u32 = 0x0400;
pub const FB_MODIFIERS: u32 = 1 << 1;
pub const EVENT_FLIP_COMPLETE: u32 = 0x02;

pub const MODE_TYPE_PREFERRED: u32 = 1 << 3;
pub const MODE_FLAG_INTERLACE: u32 = 1 << 4;
pub const MODE_FLAG_DBLSCAN: u32 = 1 << 5;
/// `connection` of a connector with a display.
pub const CONNECTED: u32 = 1;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SetClientCap {
    pub capability: u64,
    pub value: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CardRes {
    pub fb_id_ptr: u64,
    pub crtc_id_ptr: u64,
    pub connector_id_ptr: u64,
    pub encoder_id_ptr: u64,
    pub count_fbs: u32,
    pub count_crtcs: u32,
    pub count_connectors: u32,
    pub count_encoders: u32,
    pub min_width: u32,
    pub max_width: u32,
    pub min_height: u32,
    pub max_height: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ModeInfo {
    pub clock: u32,
    pub hdisplay: u16,
    pub hsync_start: u16,
    pub hsync_end: u16,
    pub htotal: u16,
    pub hskew: u16,
    pub vdisplay: u16,
    pub vsync_start: u16,
    pub vsync_end: u16,
    pub vtotal: u16,
    pub vscan: u16,
    pub vrefresh: u32,
    pub flags: u32,
    pub kind: u32,
    pub name: [u8; 32],
}

impl ModeInfo {
    /// As the kernel takes it in a property blob.
    pub fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(size_of::<ModeInfo>());
        out.extend(self.clock.to_ne_bytes());
        let timings = [
            self.hdisplay,
            self.hsync_start,
            self.hsync_end,
            self.htotal,
            self.hskew,
            self.vdisplay,
            self.vsync_start,
            self.vsync_end,
            self.vtotal,
            self.vscan,
        ];
        out.extend(timings.iter().flat_map(|t| t.to_ne_bytes()));
        for word in [self.vrefresh, self.flags, self.kind] {
            out.extend(word.to_ne_bytes());
        }
        out.extend(self.name);
        out
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GetConnector {
    pub encoders_ptr: u64,
    pub modes_ptr: u64,
    pub props_ptr: u64,
    pub prop_values_ptr: u64,
    pub count_modes: u32,
    pub count_props: u32,
    pub count_encoders: u32,
    pub encoder_id: u32,
    pub connector_id: u32,
    pub connector_type: u32,
    pub connector_type_id: u32,
    pub connection: u32,
    pub mm_width: u32,
    pub mm_height: u32,
    pub subpixel: u32,
    pub pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GetEncoder {
    pub encoder_id: u32,
    pub encoder_type: u32,
    pub crtc_id: u32,
    pub possible_crtcs: u32,
    pub possible_clones: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PlaneRes {
    pub plane_id_ptr: u64,
    pub count_planes: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GetPlane {
    pub plane_id: u32,
    pub crtc_id: u32,
    pub fb_id: u32,
    pub possible_crtcs: u32,
    pub gamma_size: u32,
    pub count_format_types: u32,
    pub format_type_ptr: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ObjectProperties {
    pub props_ptr: u64,
    pub prop_values_ptr: u64,
    pub count_props: u32,
    pub obj_id: u32,
    pub obj_type: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GetProperty {
    pub values_ptr: u64,
    pub enum_blob_ptr: u64,
    pub prop_id: u32,
    pub flags: u32,
    pub name: [u8; 32],
    pub count_values: u32,
    pub count_enum_blobs: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GetBlob {
    pub blob_id: u32,
    pub length: u32,
    pub data: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CreateBlob {
    pub data: u64,
    pub length: u32,
    pub blob_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DestroyBlob {
    pub blob_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct AddFb {
    pub fb_id: u32,
    pub width: u32,
    pub height: u32,
    pub pixel_format: u32,
    pub flags: u32,
    pub handles: [u32; 4],
    pub pitches: [u32; 4],
    pub offsets: [u32; 4],
    pub modifier: [u64; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RemoveFb {
    pub fb_id: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Atomic {
    pub flags: u32,
    pub count_objs: u32,
    pub objs_ptr: u64,
    pub count_props_ptr: u64,
    pub props_ptr: u64,
    pub prop_values_ptr: u64,
    pub reserved: u64,
    pub user_data: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PrimeHandle {
    pub handle: u32,
    pub flags: u32,
    pub fd: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GemClose {
    pub handle: u32,
    pub pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GetCap {
    pub capability: u64,
    pub value: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CreateDumb {
    pub height: u32,
    pub width: u32,
    pub bpp: u32,
    pub flags: u32,
    pub handle: u32,
    pub pitch: u32,
    pub size: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MapDumb {
    pub handle: u32,
    pub pad: u32,
    pub offset: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DestroyDumb {
    pub handle: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CloseFb {
    pub fb_id: u32,
    pub pad: u32,
}

requests! {
    CloseFb = READ | WRITE, 0xd0;
    GetCap = READ | WRITE, 0x0c;
    CreateDumb = READ | WRITE, 0xb2;
    MapDumb = READ | WRITE, 0xb3;
    DestroyDumb = READ | WRITE, 0xb4;
    GemClose = WRITE, 0x09;
    SetClientCap = WRITE, 0x0d;
    PrimeHandle = READ | WRITE, 0x2e;
    CardRes = READ | WRITE, 0xa0;
    GetEncoder = READ | WRITE, 0xa6;
    GetConnector = READ | WRITE, 0xa7;
    GetProperty = READ | WRITE, 0xaa;
    GetBlob = READ | WRITE, 0xac;
    RemoveFb = READ | WRITE, 0xaf;
    PlaneRes = READ | WRITE, 0xb5;
    GetPlane = READ | WRITE, 0xb6;
    AddFb = READ | WRITE, 0xb8;
    ObjectProperties = READ | WRITE, 0xb9;
    Atomic = READ | WRITE, 0xbc;
    CreateBlob = READ | WRITE, 0xbd;
    DestroyBlob = READ | WRITE, 0xbe;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers the C headers give, on x86-64.
    #[test]
    fn the_ioctl_numbers_are_the_kernels() {
        assert_eq!(CloseFb::NUMBER, 0xc008_64d0);
        assert_eq!(SET_MASTER, 0x641e);
        assert_eq!(DROP_MASTER, 0x641f);
        assert_eq!(CardRes::NUMBER, 0xc040_64a0);
        assert_eq!(GetConnector::NUMBER, 0xc050_64a7);
        assert_eq!(GetEncoder::NUMBER, 0xc014_64a6);
        assert_eq!(GetProperty::NUMBER, 0xc040_64aa);
        assert_eq!(ObjectProperties::NUMBER, 0xc020_64b9);
        assert_eq!(GetPlane::NUMBER, 0xc020_64b6);
        assert_eq!(AddFb::NUMBER, 0xc068_64b8);
        assert_eq!(Atomic::NUMBER, 0xc038_64bc);
        assert_eq!(CreateBlob::NUMBER, 0xc010_64bd);
        assert_eq!(PrimeHandle::NUMBER, 0xc00c_642e);
        assert_eq!(SetClientCap::NUMBER, 0x4010_640d);
        assert_eq!(GetCap::NUMBER, 0xc010_640c);
        assert_eq!(GemClose::NUMBER, 0x4008_6409);
    }

    #[test]
    fn a_mode_travels_as_its_structure() {
        let mode = ModeInfo {
            clock: 7,
            vtotal: 9,
            kind: 3,
            ..ModeInfo::default()
        };
        let bytes = mode.bytes();
        assert_eq!(bytes.len(), size_of::<ModeInfo>());
        assert_eq!(bytes.len(), 68);
        assert_eq!(bytes[..4], 7_u32.to_ne_bytes());
        assert_eq!(bytes[20..22], 9_u16.to_ne_bytes());
        assert_eq!(bytes[32..36], 3_u32.to_ne_bytes());
    }
}
