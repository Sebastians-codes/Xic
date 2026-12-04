//! What a request handler may do: touch the requesting client's objects, send
//! it events and use the shared state.

use wire::codec::{Error, HEADER_LEN, Out};
use wire::conn::{Outgoing, SendError};
use wire::proto::{Iface, wl_buffer, wl_display, wp_presentation_feedback};
use wire::trace::{Direction, Message};

use super::{ClientId, DISPLAY, Fault, Object, Objects, Resources, SERVER_ID, Shared, Trust};
use crate::handlers::wl_surface::synced;
use crate::surface::Effect;
use crate::{handlers, log};

/// A frame at the 60 Hz the nested window is shown with.
const REFRESH_NANOSECONDS: u32 = 16_666_667;

pub struct Cx<'a> {
    pub client: ClientId,
    pub objects: &'a mut Objects,
    pub resources: &'a mut Resources,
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

    /// Fires the frame callbacks of everything visible.
    pub fn fire_frames(&mut self) -> Result<(), Fault> {
        let resources = &mut *self.resources;
        resources
            .surfaces
            .take_frames(&mut resources.due, &mut resources.shown);
        let mut due = std::mem::take(&mut resources.due);
        let mut shown = std::mem::take(&mut resources.shown);
        // Truncated on purpose: the protocol's milliseconds wrap.
        let time = self.shared.now.as_millis() as u32;
        let result = due
            .drain(..)
            .try_for_each(|callback| handlers::wl_callback::done(self, callback, time));
        let result = result.and_then(|()| shown.drain(..).try_for_each(|f| self.presented(f)));
        self.resources.due = due;
        self.resources.shown = shown;
        result
    }

    /// Tells a client its content has just been shown.
    fn presented(&mut self, feedback: u32) -> Result<(), Fault> {
        let now = self.shared.now;
        let (seconds, nanoseconds) = (now.as_secs(), now.subsec_nanos());
        let sequence = self.shared.frames;
        self.send(feedback, |out| {
            wp_presentation_feedback::ev::presented(
                out,
                feedback,
                (seconds >> 32) as u32,
                seconds as u32,
                nanoseconds,
                REFRESH_NANOSECONDS,
                (sequence >> 32) as u32,
                sequence as u32,
                0,
            )
        })?;
        self.destroy(feedback)
    }

    /// Does what the surface changes asked for: counts who keeps which
    /// buffer, releases the free ones and drops callbacks that cannot fire.
    pub fn settle_surfaces(&mut self) -> Result<(), Fault> {
        let mut effects = std::mem::take(&mut self.resources.effects);
        let mut result = Ok(());
        for effect in effects.drain(..) {
            result = result.and_then(|()| self.surface_effect(effect));
        }
        // Given back for its capacity.
        self.resources.effects = effects;
        result
    }

    fn surface_effect(&mut self, effect: Effect) -> Result<(), Fault> {
        match effect {
            Effect::Hold(buffer) => {
                self.resources.shm.hold(buffer);
                Ok(())
            }
            Effect::Drop(buffer, point) => {
                if let Some(number) = point {
                    synced::release(self, buffer, number);
                }
                match self.resources.shm.release(buffer) {
                    Some(object) => self.send(object, |out| wl_buffer::ev::release(out, object)),
                    None => Ok(()),
                }
            }
            Effect::Discard(callback) => self.destroy(callback),
            Effect::Unseen(feedback) => {
                self.send(feedback, |out| {
                    wp_presentation_feedback::ev::discarded(out, feedback)
                })?;
                self.destroy(feedback)
            }
        }
    }

    /// Removes an object and tells the client its id is free again.
    pub fn destroy(&mut self, id: u32) -> Result<(), Fault> {
        if self.objects.remove(id).is_none() {
            return Err(Fault::invalid_object(DISPLAY, "destroying no object"));
        }
        self.resources.clear(id);
        // Ids of our own naming are ours to reuse; nobody is told.
        if id >= SERVER_ID {
            return Ok(());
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
