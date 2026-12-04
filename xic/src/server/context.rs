//! What a request handler may do: touch the requesting client's objects, send
//! it events and use the shared state.

use wire::codec::{Error, HEADER_LEN, Out};
use wire::conn::{Outgoing, SendError};
use wire::proto::{Iface, wl_display};
use wire::trace::{Direction, Message};

use super::{DISPLAY, Fault, Object, Objects, Shared, Trust};
use crate::log;

pub struct Cx<'a> {
    pub objects: &'a mut Objects,
    pub shared: &'a mut Shared,
    pub trust: Trust,
    pub(super) outgoing: &'a mut Outgoing,
}

impl Cx<'_> {
    /// Queues the events `write` appends, all from object `from`.
    pub fn send(
        &mut self,
        from: u32,
        write: impl FnOnce(&mut Out) -> Result<(), Error>,
    ) -> Result<(), Fault> {
        let iface = self.objects.get(from).map(|o| o.iface);
        send_traced(self.outgoing, iface, write)?;
        Ok(())
    }

    /// Creates the object a request named `id`.
    pub fn create(&mut self, id: u32, iface: Iface, version: u32) -> Result<(), Fault> {
        let object = Object { iface, version };
        self.objects.insert(id, object).map_err(Fault::new_id)
    }

    /// Removes an object and tells the client its id is free again.
    pub fn destroy(&mut self, id: u32) -> Result<(), Fault> {
        if self.objects.remove(id).is_none() {
            return Err(Fault::invalid_object(DISPLAY, "destroying no object"));
        }
        self.send(DISPLAY, |out| wl_display::ev::delete_id(out, DISPLAY, id))
    }
}

/// The one way events are queued: what `write` appends, all from an object of
/// `iface`, is traced if tracing is on.
pub(super) fn send_traced(
    outgoing: &mut Outgoing,
    iface: Option<Iface>,
    write: impl FnOnce(&mut Out) -> Result<(), Error>,
) -> Result<(), SendError> {
    outgoing.send(|out| {
        let start = out.bytes.len();
        write(out)?;
        if let Some(iface) = iface.filter(|_| log::protocol_trace()) {
            trace_events(iface, &out.bytes[start..]);
        }
        Ok(())
    })
}

/// Traces each of the whole events in `bytes`.
fn trace_events(iface: Iface, mut bytes: &[u8]) {
    while let Some(header) = bytes.first_chunk::<HEADER_LEN>() {
        let [a, b, c, d, e, f, g, h] = *header;
        let word = u32::from_ne_bytes([e, f, g, h]);
        let Some((message, rest)) = bytes.split_at_checked((word >> 16).max(8) as usize) else {
            return;
        };
        log::protocol(&Message {
            direction: Direction::Event,
            iface,
            object: u32::from_ne_bytes([a, b, c, d]),
            opcode: word as u16,
            body: &message[HEADER_LEN..],
        });
        bytes = rest;
    }
}
