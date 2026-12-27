//! The state as xic's shell is told of it: only the shapes, which the desktop
//! fills in.

use std::time::Duration;

use layout::Rect;

use crate::modes::Mode;
use crate::server::WindowRef;

/// A workspace as the shell is to see it. Its number is its place in the
/// list, from 1.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WorkspaceInfo {
    pub name: String,
    pub output: String,
    pub state: u32,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub number: u32,
    /// Whose, for its title; `None` for a window of xic's own.
    pub client: Option<WindowRef>,
    pub workspace: u32,
    pub state: u32,
    pub app_id: String,
    pub title: String,
    /// Where it lies on its output, if it floats.
    pub place: Option<Rect>,
    /// How much of its titlebar the title may take; nothing without one.
    pub titlebar: (i32, i32),
}

/// A setting as the shell is told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingInfo {
    pub name: &'static str,
    pub value: String,
    pub default: String,
    pub takes: &'static str,
    pub shape: &'static str,
}

/// Alt+Tab's cards as the shell is told of them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CardsInfo {
    /// They are the windows of a resting overview, in rows, not cards.
    pub overview: bool,
    /// The connector of their monitor; empty while there are none.
    pub output: String,
    /// The number of the window chosen.
    pub chosen: u32,
    /// The windows, from left to right, and where on the monitor their icons
    /// and titles go.
    pub titles: Vec<(u32, Rect)>,
}

/// What the shell is to write on the panel that asks what to record or share.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Label {
    Question,
    /// The same of sharing, with the app of this id if it is known.
    Share(String),
    Screens,
    Windows,
    /// The monitor of this connector.
    Screen(String),
    Area,
    /// What stands for sound alone.
    Sound,
    /// The window of this number.
    Window(u32),
    /// How an area is drawn, while one is.
    Hint,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ChoiceInfo {
    /// The connector of its monitor; empty while nothing is asked.
    pub output: String,
    pub labels: Vec<(Label, Rect)>,
}

/// The sizes and rates a monitor offers.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ModesInfo {
    /// Its connector.
    pub output: String,
    pub modes: Vec<Mode>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub workspaces: Vec<WorkspaceInfo>,
    /// Oldest first.
    pub windows: Vec<WindowInfo>,
    pub focused_output: String,
    /// The screen is locked and has been seen to be.
    pub locked: bool,
    /// A game is played: notifications are to stay quiet.
    pub quiet: bool,
    /// Since when something is recorded, and the time it is.
    pub recording: Option<Duration>,
    pub now: Duration,
    pub cards: CardsInfo,
    pub choice: ChoiceInfo,
    pub settings: Vec<SettingInfo>,
    /// Counts the changes of the settings, as of when they were written.
    pub settings_version: u64,
    /// Of the monitors that are there.
    pub modes: Vec<ModesInfo>,
    /// The same count of the monitors' changes.
    pub monitors_version: u64,
}
