//! The screen-share portal's work: a monitor's pictures taken from xic
//! (`screen`) and handed to PipeWire (`backend/pipewire`). It runs as a
//! process of its own; what xic does for a capture is not here.

mod desk;
mod memory;
mod pace;
pub mod screen;
mod service;
pub mod share;

pub use service::run;
