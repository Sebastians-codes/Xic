//! The tty backend's display: atomic modesetting of one connector through
//! DRM/KMS, frames drawn by Vulkan into images scanned out as they are, and
//! flips that pace them. `choose`, `atomic`, `cursor`, `events`, `flips`,
//! `hopeless`, `lit`, `looks`, `screens`, `tearing` and `vrr` are pure;
//! `uapi`, `card`, `dumb` and `vt` are the edge to the kernel; `plan` asks a card
//! what to show on; `output` shows scenes.
//! It owns no input and no session: whoever opens the card says when to
//! pause and go on.

pub mod atomic;
#[allow(unsafe_code)]
pub mod card;
pub mod choose;
pub mod cursor;
#[allow(unsafe_code)]
pub mod dumb;
pub mod events;
pub mod flips;
pub mod hopeless;
pub mod lit;
pub mod looks;
pub mod output;
pub mod plan;
pub mod probe;
pub mod scanout;
pub mod screen;
pub mod screens;
pub mod tearing;
pub mod tint;
#[allow(unsafe_code)]
pub mod uapi;
pub mod vrr;
#[allow(unsafe_code)]
pub mod vt;

pub use output::{Drm, Hotplug, Power, Shown};

/// `XR24`: the format scanned out.
pub const XRGB8888: u32 = u32::from_le_bytes(*b"XR24");
