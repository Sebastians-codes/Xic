//! The compositor's modules, as a library so integration tests can drive
//! them. `main.rs` is the thin binary around it.
#![deny(unsafe_code)]

pub mod args;
pub mod backend;
pub mod bench;
pub mod config;
pub mod control;
pub mod desktop;
pub mod devices;
pub mod event_loop;
pub mod handlers;
pub mod handles;
pub mod input;
pub mod log;
pub mod pace;
pub mod record;
pub mod render;
#[cfg(test)]
mod scratch;
#[cfg(test)]
mod scratch_tests;
pub mod server;
pub mod session;
pub mod shell;
pub mod surface;
pub mod wakeups;
