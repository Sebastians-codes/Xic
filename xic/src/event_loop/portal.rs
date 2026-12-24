//! The screen-share portal's socket: made when the portal is first started,
//! and whoever connects to it taken as the portal's, if they are.

use std::io;
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::path::Path;

use super::sources::Source;
use super::{Backend, EventLoop};
use crate::backend::control::peer;
use crate::log::Level;
use crate::server::Trust;

impl EventLoop {
    /// Where the portal and what it starts find xic, listening there from now
    /// on.
    pub(super) fn portal_socket(&mut self) -> io::Result<&Path> {
        if self.portal.is_none() {
            let listener = self.listener.as_ref();
            let listener = listener.ok_or_else(|| io::Error::other("xic has no socket"))?;
            self.portal = Some(listener.portal_socket()?);
        }
        let made = self.portal.as_ref().ok_or(io::ErrorKind::NotFound)?;
        Ok(made.path())
    }

    /// Whether the program at the other end is one xic started for this
    /// socket, or was started by one. A nested xic shows no more than its own
    /// window: there the scripts that try it look in this way too.
    fn is_the_portals(&self, socket: &UnixStream) -> bool {
        if matches!(self.backend, Backend::Nested(_)) {
            return true;
        }
        let found = peer::process(socket.as_fd());
        let own = |process| peer::comes_from(process, |p| self.programs.listens(p));
        let let_in = found.as_ref().is_ok_and(|&process| own(process));
        if !let_in {
            crate::log!(
                Level::Warn,
                "turned away at the portal's socket: process {found:?} is not of it"
            );
        }
        let_in
    }

    fn accept_portal(&mut self) {
        loop {
            match self.portal.as_ref().map(|p| p.accept()) {
                Some(Ok(Some(socket))) if !self.is_the_portals(&socket) => {}
                Some(Ok(Some(socket))) => {
                    if let Err(error) = self.connect_as(socket, Trust::Portal) {
                        crate::log!(Level::Warn, "a client could not be taken: {error}");
                    }
                }
                Some(Err(error)) => {
                    crate::log!(Level::Warn, "cannot accept the portal's: {error}");
                    self.refusing = Some(self.server.clients().count());
                    return;
                }
                _ => return,
            }
        }
    }
}

/// Clients of the portal's socket; left waiting, like others, while none can
/// be taken.
pub(super) const PORTAL: Source = Source {
    inputs_only: false,
    closes: true,
    watch: |event_loop| {
        if let Some(portal) = event_loop.portal.as_ref()
            && event_loop.refusing.is_none()
        {
            event_loop.polled.watch(portal.as_fd(), false);
        }
    },
    due: |_| None,
    ready: |event_loop, entries| {
        if !entries.is_empty() {
            event_loop.accept_portal();
        }
    },
};
