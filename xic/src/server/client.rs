//! One client: its connection, its objects, and the dispatch of its requests.

use std::os::fd::{AsFd, BorrowedFd};

use wire::conn::{Conn, Message};
use wire::desc::Signature;
use wire::proto::{Iface, wl_display};
use wire::trace;

use super::context::send_traced;
use super::resources::Waits;
use super::{ClientId, Cx, DISPLAY, Fault, Object, Objects, Resources, Shared, Trust};
use crate::{handlers, log};

#[derive(Debug)]
pub struct Client {
    /// Which connection this was, counted from 1: what a recording calls it.
    pub number: u64,
    pub conn: Conn,
    pub objects: Objects,
    pub resources: Resources,
    pub trust: Trust,
}

impl Client {
    /// Whether it may have clipboard tools' devices: nobody's objects are
    /// looked through for one who may not.
    pub(super) fn controls(&self) -> bool {
        self.trust != Trust::Untrusted
    }

    pub(super) fn new(number: u64, conn: Conn, trust: Trust) -> Self {
        Client {
            number,
            conn,
            objects: Objects::default(),
            resources: Resources::default(),
            trust,
        }
    }

    /// A commit waits, so the client is not read.
    pub fn held(&self) -> bool {
        self.resources.hold.is_some()
    }

    /// The fence a held commit waits for, to be watched.
    pub fn held_fence(&self) -> Option<BorrowedFd<'_>> {
        match &self.resources.hold.as_ref()?.wait {
            Waits::Fence(fence) => Some(fence.as_fd()),
            Waits::Barrier | Waits::Time => None,
        }
    }

    /// Runs every complete request, stopping at the first fault or a commit
    /// that has to wait.
    pub(super) fn dispatch(&mut self, id: ClientId, shared: &mut Shared) -> Result<(), Fault> {
        // Also after a held commit took effect, with no request left to run.
        self.resources.asked = true;
        let (incoming, outgoing) = self.conn.split();
        while self.resources.hold.is_none()
            && let Some(mut message) = incoming.next_message()?
        {
            let mut cx = Cx {
                client: id,
                objects: &mut self.objects,
                resources: &mut self.resources,
                shared: &mut *shared,
                trust: self.trust,
                outgoing: &mut *outgoing,
            };
            request(&mut cx, &mut message)?;
        }
        Ok(())
    }

    /// Does something with this client outside the dispatch of a request.
    pub(super) fn with_cx<R>(
        &mut self,
        id: ClientId,
        shared: &mut Shared,
        act: impl FnOnce(&mut Cx<'_>) -> R,
    ) -> R {
        let (_, outgoing) = self.conn.split();
        act(&mut Cx {
            client: id,
            objects: &mut self.objects,
            resources: &mut self.resources,
            shared,
            trust: self.trust,
            outgoing,
        })
    }

    pub(super) fn post_error(&mut self, object: u32, code: u32, message: &str) {
        // The client is being dropped; if this cannot be queued, it just is.
        let (_, outgoing) = self.conn.split();
        let _ = send_traced(outgoing, Some(Iface::WlDisplay), |out| {
            wl_display::ev::error(out, DISPLAY, object, code, message)
        });
    }
}

fn request(cx: &mut Cx<'_>, message: &mut Message<'_>) -> Result<(), Fault> {
    let id = message.object;
    let Some(object) = cx.objects.get(id) else {
        return Err(Fault::invalid_object(DISPLAY, "request to no object"));
    };
    if log::protocol_trace() {
        log::protocol(&trace::Message {
            direction: trace::Direction::Request,
            iface: object.iface,
            object: id,
            opcode: message.opcode,
            body: message.body,
        });
    }
    let signature = object.iface.requests().get(usize::from(message.opcode));
    if !signature.is_some_and(|s| admits(object, s)) {
        return Err(Fault::invalid_method(id, "no such request at this version"));
    }
    handlers::request(cx, id, object, message)
}

/// Whether an object is new enough to have a request.
fn admits(object: Object, request: &Signature) -> bool {
    request.since <= object.version
}

#[cfg(test)]
mod tests {
    use super::*;

    fn surface(version: u32) -> Object {
        Object {
            iface: Iface::WlSurface,
            version,
        }
    }

    fn damage_buffer() -> &'static Signature {
        let requests = Iface::WlSurface.requests();
        requests.iter().find(|s| s.name == "damage_buffer").unwrap()
    }

    #[test]
    fn accepts_a_request_the_version_has() {
        assert!(admits(surface(4), damage_buffer()));
        assert!(admits(surface(6), damage_buffer()));
    }

    #[test]
    fn rejects_a_request_newer_than_the_object() {
        assert!(!admits(surface(3), damage_buffer()));
    }
}
