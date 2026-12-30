//! What input means: pure, but for `evdev.rs`, the edge that reads devices.
//! Events come from a backend or from the session's devices; this decides
//! what they ask for, without a keymap compiler.

pub mod bindings;
pub mod binds;
pub mod codes;
pub mod devices;
#[allow(unsafe_code)]
pub mod evdev;
pub mod held;
pub mod keyboard;
pub mod keymap;
pub mod layouts;
pub mod pointer;
pub mod shortcut;
pub mod stream;
pub mod touchpad;
