//! A GPU test under the validation layer: it fails on any error reported
//! while it ran, and says so when the layer is not installed.

use xic::render::vulkan::validation;

pub struct Validated;

impl Validated {
    /// Before the first renderer is made; kept until after the last is gone.
    pub fn ask() -> Self {
        if !validation::ask().expect("asking for validation") {
            eprintln!("VK_LAYER_KHRONOS_validation is not installed: running without it");
        }
        Validated
    }
}

impl Drop for Validated {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let errors = validation::errors();
            assert!(errors.is_empty(), "Vulkan validation: {errors:#?}");
        }
    }
}
