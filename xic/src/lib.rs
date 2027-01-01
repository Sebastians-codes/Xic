//! The compositor's modules, as a library so integration tests can drive
//! them. `main.rs` is the thin binary around it.
#![deny(unsafe_code)]

pub mod args;
pub mod backend;
pub mod bench;
pub mod config;
pub mod control;
pub mod copying;
pub mod desktop;
pub mod devices;
pub mod event_loop;
pub mod game;
pub mod handlers;
pub mod handles;
pub mod input;
pub mod latency;
pub mod log;
pub mod modes;
pub mod night;
pub mod pace;
pub mod record;
pub mod render;
pub mod reopen;
pub mod rules;
#[cfg(test)]
mod scratch;
#[cfg(test)]
mod scratch_tests;
pub mod server;
pub mod session;
pub mod shell;
pub mod surface;
pub mod wakeups;

/// The version of the sources this was built from (`build.rs`).
pub const VERSION: &str = env!("XIC_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn the_version_is_a_commit_or_says_it_is_unknown() {
        let version = super::VERSION;
        let commit = version.split("-dirty.").next().unwrap();
        let hex = commit.len() >= 12 && commit.bytes().all(|b| b.is_ascii_hexdigit());
        assert!(hex || version == "unknown", "{version}");
    }
}
