//! The screen-share portal's work: a monitor's pictures taken from xic
//! (`screen`) and handed to PipeWire (`backend/pipewire`), and the still
//! pictures programs ask it for (`shot`). It runs as a
//! process of its own; what xic does for a capture is not here.

mod desk;
pub mod memory;
mod pace;
pub mod screen;
mod service;
pub mod share;
mod shot;
mod tools;

pub use service::run;
