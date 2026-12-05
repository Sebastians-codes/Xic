//! Buffers a display reads directly: a client's own, scanned out. None is
//! given back while it is, whether by `wl_buffer.release` or a release point:
//! what would let go of it waits until the display shows something else.

use super::{ClientId, Cx, Fault, Server};
use crate::render::scene::SurfaceKey;
use crate::shell::Kind;
use crate::surface::{BufferId, Effect};

/// One loan of a buffer to a display; each is given back once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lent {
    pub client: ClientId,
    pub buffer: BufferId,
}

impl Cx<'_> {
    /// Whether letting go of `buffer` has to wait for a display; if so it is
    /// kept to be let go later.
    pub(super) fn withheld(&mut self, buffer: BufferId, point: Option<u32>) -> bool {
        let lent = self.resources.lent.contains(&buffer);
        if lent {
            self.resources.withheld.push((buffer, point));
        }
        lent
    }

    /// A loan of `buffer` is over; with the last one, it is let go of as was
    /// asked meanwhile.
    fn given_back(&mut self, buffer: BufferId) -> Result<(), Fault> {
        let lent = &mut self.resources.lent;
        let Some(at) = lent.iter().position(|&b| b == buffer) else {
            return Ok(());
        };
        lent.swap_remove(at);
        if lent.contains(&buffer) {
            return Ok(());
        }
        let mut at = 0;
        while let Some(&(of, point)) = self.resources.withheld.get(at) {
            if of != buffer {
                at += 1;
                continue;
            }
            self.resources.withheld.remove(at);
            self.surface_effect(Effect::Drop(of, point))?;
        }
        Ok(())
    }
}

impl Server {
    /// Lends what surface `key` shows to a display that is to read it where
    /// it is.
    pub fn lend(&mut self, key: SurfaceKey) -> Option<Lent> {
        let (clients, remains) = (&self.clients, &self.shared.remains);
        let buffer = super::remains::shown_id(clients, remains, key)?;
        let client = self.clients.get_mut(key.client)?;
        client.resources.lent.push(buffer);
        Some(Lent {
            client: key.client,
            buffer,
        })
    }

    /// The display reads it no more. Nothing to do for a client that left.
    pub fn take_back(&mut self, lent: Lent) {
        self.on_client(lent.client, |cx| cx.given_back(lent.buffer));
    }

    /// Whether surface `key` asks for its frames to be shown at once.
    pub fn tears(&self, key: SurfaceKey) -> bool {
        let client = self.client(key.client);
        let surface = client.and_then(|c| c.resources.surfaces.get(key.surface));
        surface.is_some_and(|s| s.current.asynchronous)
    }

    /// What program a surface is of, as far as its client says, for a log.
    pub fn app_of(&self, key: SurfaceKey) -> &str {
        let shell = self.client(key.client).map(|c| &c.resources.shell);
        let mut windows = shell.into_iter().flat_map(|s| s.iter());
        let found = windows.find_map(|(_, x)| match &x.kind {
            Kind::Toplevel(t) if !t.app_id.is_empty() => Some(t.app_id.as_str()),
            _ => None,
        });
        found.unwrap_or("?")
    }
}
