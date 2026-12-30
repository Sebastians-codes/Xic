//! `xic_press_drag_v1`: a program running inside another's window asks for the
//! button held there, to drag with it. Answered once the client's requests are
//! handled, when both clients can be reached.

use std::os::fd::AsFd;

use wire::proto::{wl_pointer, xic_press_drag_v1};

use crate::backend::control::peer;
use crate::server::{ClientId, Cursor, Cx, Data, Fault, Server, Under};
use crate::surface::SurfaceId;

/// A request not answered yet.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Asked {
    pub client: ClientId,
    /// The object it was made with, which hears the answer.
    pub object: u32,
    pub source: u32,
    pub icon: Option<SurfaceId>,
}

impl Server {
    /// Answers the request waiting, if one is.
    pub(crate) fn settle_press_drag(&mut self) {
        let Some(asked) = self.shared.dnd.asked.take() else {
            return;
        };
        // The source first: a window is told its press is over only for a
        // drag that will start.
        let under = self
            .press_held()
            .filter(|_| self.has_source(asked))
            .filter(|under| self.runs_inside(asked.client, under.hit.client));
        if let Some(under) = under {
            let button = self.shared.seat.pressed;
            let time = self.shared.stamp();
            self.on_client(under.hit.client, |cx| {
                cx.set_cursor(Cursor::Default);
                cx.end_press(button, time)?;
                cx.pointer_crossed(under, false)
            });
        }
        self.on_client(asked.client, |cx| {
            cx.answer_press_drag(asked, under.is_some())
        });
    }

    /// Whether what was offered to drag is still there.
    fn has_source(&self, asked: Asked) -> bool {
        self.clients
            .get(asked.client)
            .is_some_and(|client| matches!(client.resources.data(asked.source), Data::Source(..)))
    }

    /// Where the pointer is, if a button is held that was pressed on the
    /// client it is over, and nothing is dragged yet.
    fn press_held(&self) -> Option<Under> {
        let seat = &self.shared.seat;
        let (client, _) = seat.press?;
        let held = seat.buttons.contains(&seat.pressed) && !self.dragging();
        seat.pointer.filter(|u| held && u.hit.client == client)
    }

    /// Whether the process of `asker` was started by that of `owner`.
    fn runs_inside(&mut self, asker: ClientId, owner: ClientId) -> bool {
        let found = self.clients.get(asker).zip(self.clients.get(owner));
        let Some((asker, owner)) = found else {
            return false;
        };
        let xic = self.shared.process;
        self.shared
            .answers
            .descends(|| peer::descends(asker.conn.as_fd(), owner.conn.as_fd(), xic))
    }
}

impl Cx<'_> {
    /// Tells a window its button is up: it did not start this drag, so it
    /// cannot know its press is over, and some keep a button down past a leave.
    fn end_press(&mut self, button: u32, time: u32) -> Result<(), Fault> {
        let serial = self.input_serial();
        let state = wl_pointer::button_state::RELEASED;
        self.each_pointer(|cx, object| {
            cx.send(object, |out| {
                wl_pointer::ev::button(out, object, serial, time, button, state)
            })
        })
    }

    fn answer_press_drag(&mut self, asked: Asked, allowed: bool) -> Result<(), Fault> {
        if !allowed {
            return self.refuse_press_drag(asked.object);
        }
        self.start_drag(Some(asked.source), asked.icon)?;
        self.send(asked.object, |out| {
            xic_press_drag_v1::ev::started(out, asked.object)
        })
    }

    pub(crate) fn refuse_press_drag(&mut self, object: u32) -> Result<(), Fault> {
        self.send(object, |out| xic_press_drag_v1::ev::refused(out, object))
    }

    /// Keeps a request until the client's requests are all handled; with one
    /// kept already this one is refused at once.
    pub(crate) fn ask_press_drag(
        &mut self,
        object: u32,
        source: u32,
        icon: Option<SurfaceId>,
    ) -> Result<(), Fault> {
        if self.shared.dnd.asked.is_some() {
            return self.refuse_press_drag(object);
        }
        let client = self.client;
        self.shared.dnd.asked = Some(Asked {
            client,
            object,
            source,
            icon,
        });
        Ok(())
    }
}
