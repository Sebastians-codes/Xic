//! The one `Action` enum and its dispatch. Each submodule holds one family of
//! actions; afterwards views are refitted and changes reported.

mod focus;
mod movement;
mod sizing;
mod windows;
mod workspaces;

use std::time::Duration;

use crate::effects::Effect;
use crate::model::{Layout, WindowId, WorkspaceId};
use crate::monitor::{MonitorId, MonitorInfo};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Horizontal {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vertical {
    Up,
    Down,
}

/// Everything that changes the layout. Keybinds, IPC and the shell's events all
/// arrive as one of these.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// A new window, on the current workspace.
    OpenWindow,
    /// The window is gone.
    CloseWindow(WindowId),
    /// Ask the focused window to close.
    CloseFocused,
    FocusColumn(Horizontal),
    FocusWindow(Vertical),
    /// Swap the column with its neighbour; at the strip's end, with `cross`,
    /// move it to the next monitor.
    MoveColumn {
        to: Horizontal,
        cross: bool,
    },
    MoveWindow(Vertical),
    /// A lone window joins the neighbouring column; a stacked one leaves for a
    /// column of its own on that side.
    ConsumeOrExpel(Horizontal),
    CyclePresetWidth,
    GrowWidth,
    ShrinkWidth,
    TogglePinFull,
    ToggleFullscreen,
    FocusWorkspace(WorkspaceId),
    MoveColumnToWorkspace(WorkspaceId),
    MoveWorkspaceToMonitor {
        workspace: WorkspaceId,
        monitor: MonitorId,
    },
    /// The next or previous workspace on this monitor, rate limited.
    WheelWorkspace {
        to: Vertical,
        now: Duration,
    },
    /// A monitor appeared, or its geometry changed.
    ConnectMonitor(MonitorInfo),
    DisconnectMonitor(MonitorId),
}

impl Layout {
    /// Changes the layout and appends what the shell must now do to `out`.
    /// An action that doesn't apply (a stale handle, a strip's end) does
    /// nothing.
    pub fn apply(&mut self, action: Action, out: &mut Vec<Effect>) {
        match action {
            Action::OpenWindow => self.open_window(out),
            Action::CloseWindow(window) => self.close_window(window, out),
            Action::CloseFocused => self.close_focused(out),
            Action::FocusColumn(to) => self.focus_column(to),
            Action::FocusWindow(to) => self.focus_window(to),
            Action::MoveColumn { to, cross } => self.move_column(to, cross),
            Action::MoveWindow(to) => self.move_window(to),
            Action::ConsumeOrExpel(to) => self.consume_or_expel(to),
            Action::CyclePresetWidth => self.cycle_preset_width(),
            Action::GrowWidth => self.step_width(self.config.width_step),
            Action::ShrinkWidth => self.step_width(-self.config.width_step),
            Action::TogglePinFull => self.toggle_pin_full(),
            Action::ToggleFullscreen => self.toggle_fullscreen(),
            Action::FocusWorkspace(ws) => self.focus_workspace(ws),
            Action::MoveColumnToWorkspace(ws) => self.move_column_to_workspace(ws),
            Action::MoveWorkspaceToMonitor { workspace, monitor } => {
                self.move_workspace(workspace, &monitor);
            }
            Action::WheelWorkspace { to, now } => self.wheel_workspace(to, now),
            Action::ConnectMonitor(info) => self.connect(info),
            Action::DisconnectMonitor(id) => self.disconnect(&id),
        }
        self.settle_monitors();
        self.fit_views();
        self.report(out);
    }

    fn fit_views(&mut self) {
        for i in 0..self.workspaces.len() {
            let screen = self.screen_of(WorkspaceId(i));
            if let Some(view) = screen.map(|s| s.target_view(&self.workspaces[i])) {
                self.workspaces[i].view = view;
            }
        }
    }

    /// The strip that actions on "the focused column" work on.
    fn strip_mut(&mut self) -> &mut crate::workspace::Workspace {
        &mut self.workspaces[self.current.0]
    }
}
