//! Drags across nested xic's window. The host's drag over the window is a
//! drag of ours that the host drives, and answers; a client's drag that
//! leaves the window is handed to the host, which from then on speaks to its
//! source through us.

use std::io;
use std::os::fd::OwnedFd;

use wire::proto::wl_data_offer;

use super::{Drag, From, Giver, Told};
use crate::server::{Board, ClientId, Data, HostOrder, MOST_TYPES, Selection, Server};

/// What a drag's icon shows, as premultiplied ARGB rows.
#[derive(Debug, PartialEq, Eq)]
pub struct DragIcon {
    pub size: (i32, i32),
    /// Where it lies from the pointer.
    pub offset: (i32, i32),
    pub pixels: Vec<u32>,
}

/// What the host says of a drag; `F` is the descriptor it passes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostDrag<F = OwnedFd> {
    /// Its drag came onto our window, at a point of it.
    Entered {
        x: i32,
        y: i32,
        types: Vec<String>,
        actions: u32,
    },
    Moved {
        x: i32,
        y: i32,
    },
    /// What its drag allows changed.
    Allowed(u32),
    Left,
    Dropped,
    /// The action it settled for the drag over us.
    Agreed(u32),
    /// Of a drag of ours it has taken over: what its target accepts.
    Target(Option<String>),
    Action(u32),
    /// The target wants this type written into the descriptor.
    Send {
        kind: String,
        into: F,
    },
    Cancelled,
    Performed,
    Finished,
}

impl<F> HostDrag<F> {
    /// The same with another stand-in for the descriptor.
    pub fn with<G>(&self, file: impl FnOnce(&F) -> io::Result<G>) -> io::Result<HostDrag<G>> {
        Ok(match *self {
            Self::Entered {
                x,
                y,
                ref types,
                actions,
            } => HostDrag::Entered {
                x,
                y,
                types: types.clone(),
                actions,
            },
            Self::Moved { x, y } => HostDrag::Moved { x, y },
            Self::Allowed(actions) => HostDrag::Allowed(actions),
            Self::Left => HostDrag::Left,
            Self::Dropped => HostDrag::Dropped,
            Self::Agreed(action) => HostDrag::Agreed(action),
            Self::Target(ref kind) => HostDrag::Target(kind.clone()),
            Self::Action(action) => HostDrag::Action(action),
            Self::Send { ref kind, ref into } => HostDrag::Send {
                kind: kind.clone(),
                into: file(into)?,
            },
            Self::Cancelled => HostDrag::Cancelled,
            Self::Performed => HostDrag::Performed,
            Self::Finished => HostDrag::Finished,
        })
    }
}

impl Server {
    /// What the host said of a drag, but for where it moves the pointer,
    /// which the caller sees to.
    pub fn host_drag(&mut self, said: HostDrag) {
        match said {
            HostDrag::Entered { types, actions, .. } => self.host_drag_began(types, actions),
            HostDrag::Moved { .. } => {}
            HostDrag::Allowed(actions) => self.host_drag_allows(actions),
            HostDrag::Left if self.host_dragging() => self.drag_abort(),
            HostDrag::Dropped if self.host_dragging() => self.drag_release(),
            HostDrag::Left | HostDrag::Dropped => {}
            HostDrag::Agreed(action) => self.host_drag_agreed(action),
            HostDrag::Target(kind) => self.tell_exported(Told::Target(kind.as_deref()), false),
            HostDrag::Action(action) => self.tell_exported(Told::Action(action), false),
            HostDrag::Performed => self.tell_exported(Told::Performed, false),
            HostDrag::Cancelled => self.tell_exported(Told::Cancelled, true),
            HostDrag::Finished => self.tell_exported(Told::Finished, true),
            HostDrag::Send { kind, into } => {
                if let Some(Selection { client, source }) = self.shared.dnd.exported {
                    self.on_client(client, |cx| {
                        cx.write_into(Board::Clipboard, source, &kind, into)
                    });
                }
            }
        }
    }

    /// The host's drag is over our window from now. Nothing drags onto a
    /// locked screen.
    fn host_drag_began(&mut self, mut types: Vec<String>, actions: u32) {
        if self.locked() {
            return;
        }
        // One the host gave up on without a word, and what was dropped here
        // before: its offer makes way for the new one.
        self.drag_abort();
        let dnd = &mut self.shared.dnd;
        dnd.dropped.take_if(|d| d.from == Giver::Host);
        dnd.host_drags = dnd.host_drags.wrapping_add(1);
        dnd.settled = 0;
        if let Some(under) = self.shared.seat.pointer.take() {
            self.on_client(under.hit.client, |cx| cx.pointer_crossed(under, false));
        }
        self.reset_cursor();
        types.truncate(MOST_TYPES);
        self.shared.dnd.held = Some(Drag {
            from: From::Host { types, actions },
            over: None,
            icon: None,
            at: None,
        });
        self.shared.changed = true;
    }

    fn host_dragging(&self) -> bool {
        let held = self.shared.dnd.held.as_ref();
        held.is_some_and(|d| matches!(d.from, From::Host { .. }))
    }

    /// The offers of the host's drag: over a surface, or dropped on one.
    fn host_offers(&self) -> Option<(ClientId, Vec<u32>)> {
        let dnd = &self.shared.dnd;
        let over = dnd.held.as_ref().filter(|_| self.host_dragging());
        let over = over.and_then(|d| d.over.as_ref());
        let dropped = dnd.dropped.as_ref().filter(|d| d.from == Giver::Host);
        over.map(|o| (o.client, o.offers.clone()))
            .or_else(|| dropped.map(|d| (d.client, d.offers.clone())))
    }

    fn host_drag_allows(&mut self, allowed: u32) {
        let held = self.shared.dnd.held.as_mut();
        if let Some(From::Host { actions, .. }) = held.map(|d| &mut d.from) {
            *actions = allowed;
        }
        if let Some((client, offers)) = self.host_offers() {
            self.on_client(client, |cx| {
                for offer in offers {
                    cx.tell_offer(offer, |out| {
                        wl_data_offer::ev::source_actions(out, offer, allowed)
                    })?;
                }
                Ok(())
            });
        }
    }

    /// The action the host settled for its drag over us.
    fn host_drag_agreed(&mut self, action: u32) {
        self.shared.dnd.settled = action;
        let held = self.shared.dnd.held.as_mut();
        let over = held.and_then(|d| d.over.as_mut());
        // The client may have been told this already, as what both can do.
        if over.is_some_and(|o| std::mem::replace(&mut o.action, action) == action) {
            return;
        }
        if let Some((client, offers)) = self.host_offers() {
            self.on_client(client, |cx| {
                for offer in offers {
                    cx.tell_offer(offer, |out| wl_data_offer::ev::action(out, offer, action))?;
                }
                Ok(())
            });
        }
    }

    /// A client's drag that has a source has left the window: the host takes
    /// it over, and the button's release goes to it.
    pub fn export_drag(&mut self) {
        let Some(Drag {
            from:
                From::Client {
                    client,
                    source: Some(source),
                },
            icon,
            ..
        }) = self.shared.dnd.held
        else {
            return;
        };
        let selection = Selection { client, source };
        let data = self.client(client).map(|c| c.resources.data(source));
        let Some(Data::Source(_, types)) = data else {
            return;
        };
        let types = types.clone();
        let actions = self.shared.dnd_actions.of(selection);
        let icon = icon.and_then(|icon| self.drag_icon(client, icon));
        self.abandon_export();
        self.drag_off();
        self.let_go();
        self.shared.seat.buttons.clear();
        self.shared.dnd.exported = Some(selection);
        self.shared.boards.tell_host(HostOrder::DragStart {
            types,
            actions,
            icon,
        });
    }

    /// A button came up that the host should have kept to itself: it never
    /// took the drag over, and nothing will come of it.
    pub(in crate::server) fn abandon_export(&mut self) -> bool {
        let exported = self.shared.dnd.exported.is_some();
        self.tell_exported(Told::Cancelled, true);
        exported
    }

    /// What the host says to the source of the drag it took over.
    fn tell_exported(&mut self, told: Told<'_>, over: bool) {
        let Some(Selection { client, source }) = self.shared.dnd.exported else {
            return;
        };
        self.report(client, source, told);
        if over {
            self.shared.dnd.exported = None;
            self.shared.boards.tell_host(HostOrder::DragEnd);
        }
    }

    /// The source of the drag the host has, or its client, is gone.
    pub(super) fn exported_gone(&mut self, client: ClientId, source: Option<u32>) {
        let exported = self.shared.dnd.exported;
        if exported.is_some_and(|e| e.client == client && source.is_none_or(|s| e.source == s)) {
            self.shared.dnd.exported = None;
            self.shared.boards.tell_host(HostOrder::DragEnd);
        }
    }
}
