//! Reopening after a restart: what is remembered of the open windows, as
//! text, when it is to be written, what is started for it and which window
//! gets which place. Pure: files, programs and clocks are others'
//! (`backend/state_file.rs`, `event_loop/reopen.rs`).
//!
//! What is remembered never says what a window showed: no title, no contents,
//! no arguments, folder or environment of a program.

mod due;
pub mod entries;
mod plan;
mod returning;
mod starts;
mod text;

#[cfg(test)]
mod tests;

use std::time::Duration;

use layout::{MonitorId, Stand};

pub use due::Due;
pub use plan::{Plan, plan};
pub use returning::{By, LAPSE, Place, Returning, SETTLED};
pub use starts::Starts;
pub use text::{Damaged, MOST_TEXT, end, parse, program, write};

/// The most windows remembered.
pub const MOST_WINDOWS: usize = 200;

/// The longest app id remembered, in bytes; a window with a longer one is
/// left out.
pub const LONGEST_APP: usize = 256;

/// xic failing this soon after it began to open windows again may have failed
/// over them: the next start opens none.
pub const TRIAL: Duration = Duration::from_secs(60);

/// Everything remembered of a session.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Session {
    /// Each monitor and the workspace it showed.
    pub shown: Vec<(MonitorId, String)>,
    /// Each workspace and the monitor it was on.
    pub homes: Vec<(String, MonitorId)>,
    /// The workspace that had the focus.
    pub focus: Option<String>,
    pub windows: Vec<Window>,
    /// The programs that ran with no arguments, by [`Window::process`]: their
    /// paths, as bytes.
    pub programs: Vec<(u32, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    pub app: String,
    /// Windows of one process have the same number, which is not the
    /// system's.
    pub process: u32,
    pub workspace: String,
    pub stand: Stand,
    pub fullscreen: bool,
    /// It had the focus of its workspace.
    pub focused: bool,
}

/// Whether windows of this app id are remembered: one that says none cannot
/// be found again.
pub fn remembers(app: &str) -> bool {
    !app.is_empty() && app.len() <= LONGEST_APP
}
