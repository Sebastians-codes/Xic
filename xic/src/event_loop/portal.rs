//! The screen-share portal's socket: made when the portal is first started,
//! and everyone who connects to it taken as the portal's.

use std::io;
use std::os::fd::AsFd;
use std::path::Path;

use super::EventLoop;
use super::sources::Source;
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

    /// The portal's socket for a screenshot bind; `None`, said why, where
    /// screen capture is off or the socket cannot be made.
    pub(super) fn capture_socket(&mut self) -> Option<std::path::PathBuf> {
        if !crate::config::SCREEN_CAPTURE {
            crate::log!(Level::Warn, "screenshots: screen capture is off");
            return None;
        }
        match self.portal_socket() {
            Ok(path) => Some(path.to_owned()),
            Err(error) => {
                crate::log!(
                    Level::Warn,
                    "screenshots: no socket to capture through: {error}"
                );
                None
            }
        }
    }

    fn accept_portal(&mut self) {
        loop {
            match self.portal.as_ref().map(|p| p.accept()) {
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
