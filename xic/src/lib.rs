//! The compositor's modules, as a library so integration tests can drive
//! them. `main.rs` is the thin binary around it.
#![deny(unsafe_code)]

pub mod log;
pub mod wakeups;
