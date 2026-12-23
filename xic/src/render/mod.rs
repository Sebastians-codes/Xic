//! Turning layout state into a picture: `scene` describes it (pure), `cpu`
//! draws it into memory, `vulkan` with the GPU. Neither knows about backends or protocols.

pub mod arrow;
pub mod blur;
pub mod capture;
pub mod choice;
pub mod cpu;
pub mod glyphs;
pub mod overlay;
pub mod round;
pub mod scale;
pub mod scene;
pub mod vulkan;
pub mod xcursor;
