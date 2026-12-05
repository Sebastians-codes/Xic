//! `libgbm.so.1`, opened at run time like the Vulkan loader, for the one
//! thing we may use it for: buffers a display can scan out. On NVIDIA only
//! the driver's own allocator makes such; images Vulkan makes and exports
//! flicker as garbage on screen.

use std::ffi::{CStr, c_void};
use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::ptr::NonNull;
use std::rc::Rc;

use layout::Size;

use super::layout::Allocated;
use crate::backend::drm_node::DrmNode;

pub const LIBRARY: &CStr = c"libgbm.so.1";

const XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
const USE_SCANOUT: u32 = 1 << 0;
const USE_RENDERING: u32 = 1 << 2;

type Raw = *mut c_void;

/// The functions of `gbm.h` we call.
struct Functions {
    create_device: unsafe extern "C" fn(i32) -> Raw,
    device_destroy: unsafe extern "C" fn(Raw),
    create: unsafe extern "C" fn(Raw, u32, u32, u32, *const u64, u32, u32) -> Raw,
    destroy: unsafe extern "C" fn(Raw),
    fd: unsafe extern "C" fn(Raw) -> i32,
    modifier: unsafe extern "C" fn(Raw) -> u64,
    planes: unsafe extern "C" fn(Raw) -> i32,
    /// `union gbm_bo_handle`, returned as its widest member.
    handle: unsafe extern "C" fn(Raw, i32) -> u64,
    offset: unsafe extern "C" fn(Raw, i32) -> u32,
    stride: unsafe extern "C" fn(Raw, i32) -> u32,
}

struct Library(NonNull<c_void>);

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, closed once, after all made through it.
        unsafe { libc::dlclose(self.0.as_ptr()) };
    }
}

impl Library {
    fn open(name: &CStr) -> Result<Self, String> {
        // SAFETY: a NUL-terminated name; loading a system library runs its
        // initializers, which is what asking for it means.
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        let handle = NonNull::new(handle);
        handle
            .map(Library)
            .ok_or_else(|| format!("{name:?} cannot be loaded"))
    }

    fn symbol(&self, name: &CStr) -> Result<*mut c_void, String> {
        // SAFETY: an open handle and a NUL-terminated name.
        let found = unsafe { libc::dlsym(self.0.as_ptr(), name.as_ptr()) };
        match found.is_null() {
            true => Err(format!("it has no {name:?}")),
            false => Ok(found),
        }
    }

    fn functions(&self) -> Result<Functions, String> {
        macro_rules! load {
            ($name:literal) => {
                // SAFETY: the symbol of this name in libgbm is the function
                // `gbm.h` declares, whose type the field gives.
                unsafe { function(self.symbol($name)?) }
            };
        }
        Ok(Functions {
            create_device: load!(c"gbm_create_device"),
            device_destroy: load!(c"gbm_device_destroy"),
            create: load!(c"gbm_bo_create_with_modifiers2"),
            destroy: load!(c"gbm_bo_destroy"),
            fd: load!(c"gbm_bo_get_fd"),
            modifier: load!(c"gbm_bo_get_modifier"),
            planes: load!(c"gbm_bo_get_plane_count"),
            handle: load!(c"gbm_bo_get_handle_for_plane"),
            offset: load!(c"gbm_bo_get_offset"),
            stride: load!(c"gbm_bo_get_stride_for_plane"),
        })
    }
}

/// A symbol as the function it is.
///
/// # Safety
/// `F` must be the type of the function `symbol` points at.
unsafe fn function<F: Copy>(symbol: *mut c_void) -> F {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>()) };
    // SAFETY: of one size, and what it points at is the caller's word.
    unsafe { std::mem::transmute_copy(&symbol) }
}

/// The allocator on one GPU.
pub struct Gbm {
    functions: Functions,
    device: NonNull<c_void>,
    /// The device uses it until destroyed.
    _node: File,
    /// Last: nothing of it may be called once it is closed.
    _library: Library,
}

impl Drop for Gbm {
    fn drop(&mut self) {
        // SAFETY: made in `open`, destroyed once; every buffer holds on to
        // us, so none is left.
        unsafe { (self.functions.device_destroy)(self.device.as_ptr()) };
    }
}

/// The path of a render node, which is named by its minor number.
fn path(node: DrmNode) -> String {
    format!("/dev/dri/renderD{}", node.minor)
}

impl Gbm {
    /// On the GPU of this render node, by `library`, usually [`LIBRARY`].
    pub fn open(library: &CStr, node: DrmNode) -> Result<Rc<Gbm>, String> {
        let path = path(node);
        // The render node: opening the card itself could make us its master.
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path);
        let file = file.map_err(|e| format!("{path}: {e}"))?;
        if DrmNode::of(path.as_ref()).ok() != Some(node) {
            return Err(format!("{path} is not the GPU's render node"));
        }
        Gbm::on(library, file)
    }

    /// On a DRM device someone opened: the render node, or the card whose
    /// display scans the buffers out.
    pub fn on(library: &CStr, file: File) -> Result<Rc<Gbm>, String> {
        let library = Library::open(library)?;
        let functions = library.functions()?;
        // SAFETY: a DRM descriptor that stays open as long as the device.
        let device = unsafe { (functions.create_device)(file.as_raw_fd()) };
        let device = NonNull::new(device).ok_or("it takes no device of this GPU")?;
        Ok(Rc::new(Gbm {
            functions,
            device,
            _node: file,
            _library: library,
        }))
    }

    /// A buffer of `size` to draw `XRGB8888` into and scan out, in one of
    /// `modifiers`.
    pub fn allocate(self: &Rc<Self>, size: Size, modifiers: &[u64]) -> Result<Buffer, String> {
        let (width, height) = (size.w.max(1) as u32, size.h.max(1) as u32);
        let count = u32::try_from(modifiers.len()).map_err(|_| "too many layouts")?;
        let use_for = USE_SCANOUT | USE_RENDERING;
        // SAFETY: a live device, and a list of `count` that outlives the call.
        let raw = unsafe {
            let list = modifiers.as_ptr();
            let device = self.device.as_ptr();
            (self.functions.create)(device, width, height, XRGB8888, list, count, use_for)
        };
        let raw = NonNull::new(raw).ok_or("it makes no such buffer in these layouts")?;
        Ok(Buffer {
            gbm: Rc::clone(self),
            raw,
        })
    }
}

/// A buffer object. Its memory lives on while anything imported it, so it is
/// let go as soon as that is done: on the card's own descriptor it holds a
/// handle that adding a framebuffer would be given too, and then close.
pub struct Buffer {
    gbm: Rc<Gbm>,
    raw: NonNull<c_void>,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: made by this device, destroyed once.
        unsafe { (self.gbm.functions.destroy)(self.raw.as_ptr()) };
    }
}

impl Buffer {
    /// A new descriptor of its memory.
    pub fn export(&self) -> Result<OwnedFd, String> {
        // SAFETY: a live buffer.
        let fd = unsafe { (self.gbm.functions.fd)(self.raw.as_ptr()) };
        match fd {
            // SAFETY: a new descriptor that is ours.
            0.. => Ok(unsafe { OwnedFd::from_raw_fd(fd) }),
            _ => Err("its memory cannot be exported".to_owned()),
        }
    }
}

impl Allocated for Buffer {
    fn modifier(&self) -> u64 {
        // SAFETY: a live buffer.
        unsafe { (self.gbm.functions.modifier)(self.raw.as_ptr()) }
    }

    fn planes(&self) -> i32 {
        // SAFETY: a live buffer.
        unsafe { (self.gbm.functions.planes)(self.raw.as_ptr()) }
    }

    fn memory(&self, plane: i32) -> u64 {
        // SAFETY: a live buffer; the caller asks only for planes it has. A
        // GEM handle is the union's low 32 bits.
        unsafe { (self.gbm.functions.handle)(self.raw.as_ptr(), plane) & u64::from(u32::MAX) }
    }

    fn offset(&self, plane: i32) -> u32 {
        // SAFETY: as in `memory`.
        unsafe { (self.gbm.functions.offset)(self.raw.as_ptr(), plane) }
    }

    fn stride(&self, plane: i32) -> u32 {
        // SAFETY: as in `memory`.
        unsafe { (self.gbm.functions.stride)(self.raw.as_ptr(), plane) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NODE: DrmNode = DrmNode {
        major: 226,
        minor: 128,
    };

    #[test]
    fn accepts_a_render_node_by_its_minor_number() {
        assert_eq!(path(NODE), "/dev/dri/renderD128");
    }

    #[test]
    fn rejects_a_missing_library_one_that_is_not_gbm_and_a_missing_node() {
        let why = |library| {
            let file = File::open("/dev/null").unwrap();
            Gbm::on(library, file).err().expect("no allocator")
        };
        assert!(why(c"libxic-no-such-library.so.1").contains("cannot be loaded"));
        assert!(why(c"libc.so.6").contains("gbm_create_device"));
        let nowhere = DrmNode {
            major: 226,
            minor: 4000,
        };
        let error = Gbm::open(LIBRARY, nowhere).err().expect("no such node");
        assert!(error.contains("renderD4000"), "{error}");
    }
}
