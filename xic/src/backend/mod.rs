//! The edge to the system: backends feed events in and show frames, and know
//! nothing about protocols. Also the other system calls of the loop.

pub mod headless;
pub mod peer;
#[allow(unsafe_code)]
pub mod poll;
