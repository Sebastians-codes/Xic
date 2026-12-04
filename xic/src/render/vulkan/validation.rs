//! Vulkan's validation layer, for the tests that run on a real GPU: once
//! asked for, instances made afterwards load it if it is installed, and
//! every error it reports is kept for the test to fail on. xic itself never
//! asks.

use std::ffi::{CStr, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use ash::vk;

use super::loader::{LIBRARY, Loader};
use super::{Error, call};

pub const LAYER: &CStr = c"VK_LAYER_KHRONOS_validation";

static ASKED: AtomicBool = AtomicBool::new(false);
static ERRORS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Has instances made from now on report validation errors; false if the
/// layer is not installed, and then there is nobody to report any.
pub fn ask() -> Result<bool, Error> {
    ASKED.store(true, Ordering::Relaxed);
    installed(&Loader::open(LIBRARY)?)
}

/// The errors reported so far.
pub fn errors() -> Vec<String> {
    ERRORS.lock().map(|e| e.clone()).unwrap_or_default()
}

pub(super) fn asked() -> bool {
    ASKED.load(Ordering::Relaxed)
}

pub(super) fn installed(loader: &Loader) -> Result<bool, Error> {
    // SAFETY: the loader's own entry point.
    let layers = unsafe { loader.entry.enumerate_instance_layer_properties() };
    let layers = call("vkEnumerateInstanceLayerProperties", layers)?;
    Ok(layers.iter().any(|l| l.layer_name_as_c_str() == Ok(LAYER)))
}

unsafe extern "system" fn keep(
    _: vk::DebugUtilsMessageSeverityFlagsEXT,
    _: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _: *mut c_void,
) -> vk::Bool32 {
    // SAFETY: Vulkan passes data that is valid for the call, or none.
    let message = unsafe { data.as_ref() }.and_then(|d| {
        // SAFETY: part of the same data.
        unsafe { d.message_as_c_str() }
    });
    let text = message.map_or_else(String::new, |m| m.to_string_lossy().into_owned());
    // Nothing here may unwind into the driver.
    if let Ok(mut errors) = ERRORS.lock() {
        errors.push(text);
    }
    vk::FALSE
}

/// What a messenger is told of: validation errors. The loader's own general
/// ones are not: it reports a refused queue priority as an error, which the
/// renderer expects and recovers from.
pub(super) fn wanted() -> vk::DebugUtilsMessengerCreateInfoEXT<'static> {
    vk::DebugUtilsMessengerCreateInfoEXT::default()
        .message_severity(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR)
        .message_type(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION)
        .pfn_user_callback(Some(keep))
}

/// An instance's messenger. It must be dropped before the instance is
/// destroyed.
pub(super) struct Messenger {
    functions: ash::ext::debug_utils::Instance,
    raw: vk::DebugUtilsMessengerEXT,
}

impl Messenger {
    /// `instance` was made with the debug utils extension.
    pub fn new(loader: &Loader, instance: &ash::Instance) -> Result<Self, Error> {
        let functions = ash::ext::debug_utils::Instance::new(&loader.entry, instance);
        // SAFETY: a live instance with the extension; the callback takes no
        // user data.
        let raw = unsafe { functions.create_debug_utils_messenger(&wanted(), None) };
        Ok(Messenger {
            raw: call("vkCreateDebugUtilsMessengerEXT", raw)?,
            functions,
        })
    }
}

impl Drop for Messenger {
    fn drop(&mut self) {
        // SAFETY: made by us for an instance that still lives.
        unsafe {
            self.functions.destroy_debug_utils_messenger(self.raw, None);
        }
    }
}

#[cfg(all(test, feature = "hw"))]
mod tests {
    use super::*;

    /// Says `text` with this severity on an instance with our messenger.
    fn say(
        severity: vk::DebugUtilsMessageSeverityFlagsEXT,
        kind: vk::DebugUtilsMessageTypeFlagsEXT,
        text: &CStr,
    ) {
        let loader = Loader::open(LIBRARY).unwrap();
        let extensions = [ash::ext::debug_utils::NAME.as_ptr()];
        let info = vk::InstanceCreateInfo::default().enabled_extension_names(&extensions);
        // SAFETY: `info` and the names live across the call.
        let instance = unsafe { loader.entry.create_instance(&info, None) }.unwrap();
        let messenger = Messenger::new(&loader, &instance).unwrap();
        let data = vk::DebugUtilsMessengerCallbackDataEXT::default().message(text);
        // SAFETY: a live instance with the extension, and data that lives
        // across the call.
        unsafe {
            messenger
                .functions
                .submit_debug_utils_message(severity, kind, &data);
        }
        drop(messenger);
        // SAFETY: made above; its messenger is gone.
        unsafe { instance.destroy_instance(None) };
    }

    #[test]
    fn keeps_a_validation_error_and_neither_a_warning_nor_a_general_one() {
        use vk::DebugUtilsMessageSeverityFlagsEXT as Severity;
        use vk::DebugUtilsMessageTypeFlagsEXT as Kind;
        say(Severity::WARNING, Kind::VALIDATION, c"xic-warned");
        say(Severity::ERROR, Kind::GENERAL, c"xic-general");
        say(Severity::ERROR, Kind::VALIDATION, c"xic-erred");
        let kept: Vec<String> = errors()
            .into_iter()
            .filter(|e| e.starts_with("xic-"))
            .collect();
        assert_eq!(kept, ["xic-erred"]);
    }
}
