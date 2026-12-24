//! The Vulkan renderer: draws a scene with the GPU, offscreen to be read back
//! or into images shared with the host as dmabufs.
//!
//! The libvulkan loader is opened at run time (`loader`); which GPU and queue
//! are used is decided by pure code (`select`) over what the driver reports.
//! A scene becomes a list of rectangles covering the areas to redraw
//! (`instances`, pure) that one recorded command buffer per image draws;
//! clients' buffers are textures that only their damage is copied into
//! (`cache`, pure, decides what), their dmabufs are
//! sampled where they are, imported ahead on a thread (`ahead`). What the driver compiled is kept on disk
//! (`store`). Images shared with a display or host are allocated through GBM
//! (`gbm`). All `unsafe` of the renderer is in `loader`, `device`,
//! `allocator`, `blur`, `buffer`, `image`, `export`, `import`, `gbm`, `hostmem`,
//! `textures`, `pipeline`,
//! `signal`,
//! `commands`, `store`, `validation` and, for clips, in `video`.

pub mod ahead;
#[allow(unsafe_code)]
mod allocator;
#[allow(unsafe_code)]
mod blur;
#[allow(unsafe_code)]
mod buffer;
pub mod cache;
#[allow(unsafe_code)]
mod commands;
#[allow(unsafe_code)]
mod device;
#[allow(unsafe_code)]
mod export;
#[allow(unsafe_code)]
pub mod gbm;
#[allow(unsafe_code)]
mod hostmem;
#[allow(unsafe_code)]
mod image;
#[allow(unsafe_code)]
mod import;
pub mod instances;
#[allow(unsafe_code)]
pub mod loader;
#[allow(unsafe_code)]
mod pipeline;
mod renderer;
pub mod select;
#[allow(unsafe_code)]
mod signal;
pub mod staging;
#[allow(unsafe_code)]
mod store;
#[allow(unsafe_code)]
mod textures;
#[allow(unsafe_code)]
pub mod validation;
pub mod video;

use std::fmt;

use ash::vk;

pub use device::gpus;
pub use export::Export;
pub use renderer::Renderer;

#[derive(Debug)]
pub enum Error {
    /// No usable libvulkan.
    NoLoader(String),
    NoDevice(select::Refusal),
    /// A Vulkan call failed.
    Call(&'static str, vk::Result),
    /// The scene has more rectangles than one frame takes.
    TooMuch,
    /// No buffers a display can scan out, and why.
    NoBuffers(String),
    /// The GPU encodes no video, or not this one.
    NoEncoder(&'static str),
    /// Nothing has been sized or drawn yet.
    NoFrame,
    /// A submission could not be waited for: the renderer is done for.
    Broken,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NoLoader(why) => write!(f, "Vulkan is not available: {why}"),
            Error::NoDevice(refusal) => write!(f, "no GPU to render with: {refusal}"),
            Error::Call(call, result) => write!(f, "{call} failed: {result}"),
            Error::TooMuch => f.write_str("the scene has too many rectangles"),
            Error::NoBuffers(why) => write!(f, "no buffers a display can scan out: {why}"),
            Error::NoEncoder(why) => write!(f, "no clips: {why}"),
            Error::NoFrame => f.write_str("no frame has been drawn"),
            Error::Broken => {
                f.write_str("the GPU did not finish in time: the renderer is unusable")
            }
        }
    }
}

impl std::error::Error for Error {}

/// Names the call in a Vulkan failure.
fn call<T>(name: &'static str, result: Result<T, vk::Result>) -> Result<T, Error> {
    result.map_err(|e| Error::Call(name, e))
}
