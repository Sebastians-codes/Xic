//! Which windows are remembered to be opened again after a restart, and
//! whose they are (SPEC.md, Session).

use std::os::fd::{AsFd, BorrowedFd};

use super::{Server, Trust, WindowRef};
use crate::reopen;
use crate::shell::{Above, Kind, Toplevel};

/// Which process a window is of.
#[derive(Debug, Clone, Copy)]
pub enum Whose<'a> {
    /// The one that connected this socket.
    Process(BorrowedFd<'a>),
    /// One of the X11 programs, all behind one connection.
    X11,
}

impl Server {
    /// The app id of a window that is remembered, and whose it is. Not games,
    /// windows over another, those a rule leaves out, and those of the
    /// programs xic starts and trusts, which it starts again itself.
    pub fn remembered(&self, window: WindowRef) -> Option<(&str, Whose<'_>)> {
        let client = self.client(window.client)?;
        let Kind::Toplevel(t) = &client.resources.shell.get(window.xdg)?.kind else {
            return None;
        };
        // The mere dialog object says nothing: GTK 4 makes one for every window.
        let left_out = t.modal
            || self.is_over_another(window, t)
            || client.trust != Trust::Untrusted
            || t.ruled.set.reopen == Some(false)
            || !reopen::remembers(&t.app_id)
            || self.is_game(window);
        let whose = match self.shared.proxy == Some(window.client) {
            true => Whose::X11,
            false => Whose::Process(client.conn.as_fd()),
        };
        (!left_out).then_some((t.app_id.as_str(), whose))
    }

    /// Whether the parent it named is there still.
    fn is_over_another(&self, window: WindowRef, t: &Toplevel) -> bool {
        let parent = match t.parent {
            None => None,
            Some(Above::Own(xdg)) => Some(WindowRef { xdg, ..window }),
            Some(Above::Foreign(number)) => self.shared.foreign.window(number),
        };
        let parent = parent.filter(|&parent| parent != window);
        let shell = |w: WindowRef| self.client(w.client)?.resources.shell.get(w.xdg);
        parent
            .and_then(shell)
            .is_some_and(|x| x.mapped && matches!(x.kind, Kind::Toplevel(_)))
    }
}
