//! Noting that windows may be elsewhere than was last written down for after
//! a restart: which actions count, and that costs a flag each.

use layout::{Action, WindowId};

use super::Desktop;
use crate::server::WindowRef;

/// What happened since it was last asked.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Moved {
    pub any: bool,
    /// A window closed.
    pub closed: bool,
}

/// Whether an action may put a window, a workspace or the focus elsewhere
/// than where it is to be found after a restart. What only time, a drag under
/// way or the pointer's wandering does is not written for; it goes along with
/// the next change.
fn counts(action: &Action) -> bool {
    !matches!(
        action,
        Action::Tick
            | Action::Grab(_)
            | Action::Drag(_)
            | Action::PointerFocus(_)
            | Action::FocusMonitor(_)
            | Action::Raise(_)
            | Action::ClientDrew { .. }
            | Action::SetLimits { .. }
            | Action::Overview(_)
            | Action::ToggleOverview
            | Action::OverviewAt(_)
            | Action::OverviewScroll(_)
            | Action::CloseFocused
            | Action::ScrollCarried
            | Action::Tune(_)
    )
}

impl Moved {
    pub(super) fn note(&mut self, action: &Action) {
        self.any |= counts(action);
        self.closed |= matches!(action, Action::CloseWindow(_));
    }
}

impl Desktop {
    /// The client's window the layout calls `window`.
    pub fn client_of(&self, window: WindowId) -> Option<WindowRef> {
        self.clients.of(window)
    }

    /// The connector of the monitor a client's window is on, whether its
    /// workspace is shown there or not.
    pub fn connector_of(&self, client: WindowRef) -> Option<&str> {
        let placement = self.layout.placement(self.clients.window(client)?)?;
        let on = self.layout.monitor_info(placement.monitor)?;
        Some(&on.connector)
    }

    /// What the shell calls this window by.
    pub fn shell_number(&self, client: WindowRef) -> Option<u32> {
        let number = self.number_of(self.clients.window(client)?);
        (number > 0).then_some(number)
    }

    /// What moved since this was last asked.
    pub fn take_moved(&mut self) -> Moved {
        std::mem::take(&mut self.moved)
    }
}

#[cfg(test)]
mod tests {
    use layout::{Horizontal, WorkspaceId};

    use super::*;

    fn noted(action: Action) -> Moved {
        let mut moved = Moved::default();
        moved.note(&action);
        moved
    }

    #[test]
    fn accepts_a_moved_column_and_another_workspace_as_changes() {
        let to = Horizontal::Left;
        for action in [
            Action::MoveColumn { to, cross: false },
            Action::FocusWorkspace(WorkspaceId(1)),
            Action::OpenWindow,
        ] {
            let moved = noted(action);
            assert!(moved.any && !moved.closed);
        }
    }

    #[test]
    fn rejects_frames_drags_and_the_pointer_as_changes() {
        for action in [Action::Tick, Action::Drag(4.0), Action::ToggleOverview] {
            assert_eq!(noted(action), Moved::default());
        }
    }
}
