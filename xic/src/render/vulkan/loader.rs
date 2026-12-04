//! Opening `libvulkan.so.1` at run time and handing ash its one entry point:
//! nothing is linked at build time.

use std::ffi::{CStr, c_void};
use std::ptr::NonNull;

use super::Error;

pub const LIBRARY: &CStr = c"libvulkan.so.1";

/// The loaded library. It is closed when dropped, so it must outlive
/// everything made through `entry`.
pub struct Loader {
    library: NonNull<c_void>,
    pub entry: ash::Entry,
}

/// What `dlerror` says about the last failure.
fn reason() -> String {
    // SAFETY: dlerror returns null or a NUL-terminated string that stays
    // valid until the next dl call on this thread.
    let message = unsafe { libc::dlerror() };
    if message.is_null() {
        return "unknown error".to_owned();
    }
    // SAFETY: non-null, so it points at such a string.
    unsafe { CStr::from_ptr(message) }
        .to_string_lossy()
        .into_owned()
}

impl Loader {
    pub fn open(library: &CStr) -> Result<Self, Error> {
        // SAFETY: a NUL-terminated name; loading a system library runs its
        // initializers, which is what asking for Vulkan means.
        let handle = unsafe { libc::dlopen(library.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        let handle = NonNull::new(handle).ok_or_else(|| Error::NoLoader(reason()))?;
        // SAFETY: an open handle and a NUL-terminated symbol name.
        let symbol = unsafe { libc::dlsym(handle.as_ptr(), c"vkGetInstanceProcAddr".as_ptr()) };
        if symbol.is_null() {
            let why = reason();
            // SAFETY: the handle opened above, closed once.
            unsafe { libc::dlclose(handle.as_ptr()) };
            return Err(Error::NoLoader(why));
        }
        // SAFETY: the symbol of this name in a Vulkan library is the function
        // of this type.
        let get_instance_proc_addr: ash::vk::PFN_vkGetInstanceProcAddr =
            unsafe { std::mem::transmute(symbol) };
        let functions = ash::StaticFn {
            get_instance_proc_addr,
        };
        // SAFETY: the entry point comes from the library, which `Loader`
        // keeps open.
        let entry = unsafe { ash::Entry::from_static_fn(functions) };
        Ok(Loader {
            library: handle,
            entry,
        })
    }
}

impl Drop for Loader {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, closed once; the renderer destroys its
        // Vulkan objects before dropping this.
        unsafe { libc::dlclose(self.library.as_ptr()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_missing_library_and_one_that_is_not_vulkan() {
        for name in [c"libxic-no-such-library.so.1", c"libc.so.6"] {
            let error = Loader::open(name).err().expect("not a Vulkan loader");
            assert!(
                error.to_string().contains("Vulkan is not available"),
                "{error}"
            );
        }
    }
}
