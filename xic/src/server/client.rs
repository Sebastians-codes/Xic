//! One client: its connection, its objects, and the dispatch of its requests.

use wire::conn::{Conn, Message};
use wire::desc::Signature;
use wire::proto::{Iface, wl_display};
use wire::trace;

use super::context::send_traced;
use super::{Cx, DISPLAY, Fault, Object, Objects, Resources, Shared, Trust};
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
    pub(super) fn new(number: u64, conn: Conn, trust: Trust) -> Self {
        Client {
            number,
            conn,
            objects: Objects::default(),
            resources: Resources::default(),
            trust,
        }
    }

    /// Runs every complete request, stopping at the first fault.
    pub(super) fn dispatch(&mut self, shared: &mut Shared) -> Result<(), Fault> {
        let (incoming, outgoing) = self.conn.split();
        while let Some(mut message) = incoming.next_message()? {
            let mut cx = Cx {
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

    /// Fires the frame callbacks of everything visible.
    pub(super) fn frame(&mut self, shared: &mut Shared) -> Result<(), Fault> {
        let resources = &mut self.resources;
        resources.surfaces.take_frames(&mut resources.due);
        let mut due = std::mem::take(&mut self.resources.due);
        let (_, outgoing) = self.conn.split();
        let mut cx = Cx {
            objects: &mut self.objects,
            resources: &mut self.resources,
            shared,
            trust: self.trust,
            outgoing,
        };
        // Truncated on purpose: the protocol's milliseconds wrap.
        let time = cx.shared.now.as_millis() as u32;
        let result = due
            .drain(..)
            .try_for_each(|callback| handlers::wl_callback::done(&mut cx, callback, time));
        self.resources.due = due;
        result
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
