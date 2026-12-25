//! A drag's way across the screen: its icon, what it is over, the drop, and
//! its end.

use wire::proto::wl_data_device;
use wire::proto::wl_data_device_manager::dnd_action;

use super::{Dropped, From, Giver, Over, Reply, Told, fixed};
use crate::render::scene::Element;
use crate::server::{ClientId, Data, DragIcon, Hit, HostOrder, Origin, Selection, Server};
use crate::surface::SurfaceId;

impl Server {
    pub fn dragging(&self) -> bool {
        self.shared.dnd.held.is_some()
    }

    pub(super) fn report(&mut self, client: ClientId, source: u32, what: Told<'_>) {
        self.on_client(client, |cx| cx.tell_source(source, what));
    }

    /// Tells whoever's drag it is what became of it.
    fn answer(&mut self, giver: Giver, reply: Reply) {
        let (client, source) = match giver {
            Giver::Client { client, source } => (client, source),
            Giver::Host => return self.answer_host(reply),
        };
        let told = match &reply {
            Reply::Target(kind) => Told::Target(kind.as_deref()),
            Reply::Action(action) => Told::Action(*action),
            Reply::Finished => Told::Finished,
            Reply::Cancelled => Told::Cancelled,
            Reply::Wished { .. } => return,
        };
        self.report(client, source, told);
    }

    fn answer_host(&mut self, reply: Reply) {
        let order = match reply {
            Reply::Target(kind) => HostOrder::DragAccept(kind),
            Reply::Wished { actions, preferred } => HostOrder::DragActions { actions, preferred },
            Reply::Finished => HostOrder::DragFinish,
            Reply::Cancelled => HostOrder::DragAbandon,
            Reply::Action(_) => return,
        };
        self.shared.boards.tell_host(order);
    }

    /// Appends what is being dragged: its icon, at the pointer moved by
    /// however the icon's commits moved it.
    pub(in crate::server) fn compose_drag_icon(&self, out: &mut Vec<Element>) {
        let Some(drag) = &self.shared.dnd.held else {
            return;
        };
        let Some(origin_client) = drag.from.client() else {
            return;
        };
        let found = drag.icon.zip(drag.at).zip(self.client(origin_client));
        let Some(((icon, (x, y)), client)) = found else {
            return;
        };
        if let Some(surface) = client.resources.surfaces.get(icon) {
            let (dx, dy) = surface.current.offset;
            let origin = (x.saturating_add(dx), y.saturating_add(dy));
            self.compose_tree(origin_client, client, icon, origin, out);
        }
    }

    /// The drag is over: its icon leaves the screen.
    pub(super) fn let_go(&mut self) {
        let Some(drag) = self.shared.dnd.held.take() else {
            return;
        };
        if let Some((icon, origin)) = drag.icon.zip(drag.from.client()) {
            self.on_client(origin, |cx| {
                cx.icon_in_sight(icon, false);
                Ok(())
            });
        }
        self.shared.changed = true;
    }

    /// The pointer is at `point`, over `hit`, while dragging.
    pub(in crate::server) fn drag_to(&mut self, point: Option<(i32, i32)>, hit: Option<Hit>) {
        let Some(drag) = &mut self.shared.dnd.held else {
            return;
        };
        if std::mem::replace(&mut drag.at, point) != point && drag.icon.is_some() {
            self.shared.changed = true;
        }
        let Some(drag) = &self.shared.dnd.held else {
            return;
        };
        let from = drag.from.clone();
        // Without a source it stays with the client that began it.
        let hit = hit.filter(|h| from.giver().is_some() || Some(h.client) == from.client());
        let now = hit.zip(point);
        let before = drag.over.as_ref().map(|o| (o.client, o.surface));
        if before == now.map(|(h, _)| (h.client, h.surface)) {
            if let Some((hit, (x, y))) = now {
                let at = (x - hit.origin.0, y - hit.origin.1);
                let over = self.shared.dnd.held.as_mut().and_then(|d| d.over.as_mut());
                if over.is_some_and(|o| std::mem::replace(&mut o.at, at) != at) {
                    self.drag_motion(hit.client, at);
                }
            }
            return;
        }
        self.drag_off();
        let Some((hit, (x, y))) = now else {
            return;
        };
        let offered = self.offered_by(&from);
        let at = (x - hit.origin.0, y - hit.origin.1);
        let mut offers = Vec::new();
        self.on_client(hit.client, |cx| {
            if cx.resources.surface(hit.surface).is_some() {
                let from = offered.as_ref().map(|(o, t, a)| (*o, t.as_slice(), *a));
                offers = cx.drag_enter(hit.surface, at, from)?;
            }
            Ok(())
        });
        if let Some(drag) = &mut self.shared.dnd.held {
            drag.over = Some(Over {
                client: hit.client,
                surface: hit.surface,
                at,
                offers,
                accepted: false,
                action: dnd_action::NONE,
            });
        }
    }

    /// What the drag offers where it enters: from where, the types and the
    /// actions allowed; nothing for a drag without a source.
    fn offered_by(&self, from: &From) -> Option<(Origin, Vec<String>, u32)> {
        match from {
            From::Client { client, source } => {
                let selection = Selection {
                    client: *client,
                    source: (*source)?,
                };
                let data = self.client(*client)?.resources.data(selection.source);
                let Data::Source(_, types) = data else {
                    return None;
                };
                let actions = self.shared.dnd_actions.of(selection);
                Some((Origin::Drag(selection), types.clone(), actions))
            }
            From::Host { types, actions } => {
                let origin = Origin::HostDrag(self.shared.dnd.host_drags());
                Some((origin, types.clone(), *actions))
            }
        }
    }

    /// A picture of the drag's icon as it is now, to give the host.
    pub(super) fn drag_icon(&mut self, client: ClientId, icon: SurfaceId) -> Option<DragIcon> {
        let (mut pixels, mut found) = (Vec::new(), None);
        self.on_client(client, |cx| {
            let offset = cx.resources.surfaces.get(icon).map(|s| s.current.offset);
            found = cx.surface_pixels(icon, &mut pixels).zip(offset);
            Ok(())
        });
        found.map(|(size, offset)| DragIcon {
            size,
            offset,
            pixels,
        })
    }

    fn drag_motion(&mut self, client: ClientId, at: (i32, i32)) {
        let time = self.shared.stamp();
        let (x, y) = (fixed(at.0), fixed(at.1));
        self.on_client(client, |cx| {
            cx.data_devices(|cx, device| {
                cx.send(device, |out| {
                    wl_data_device::ev::motion(out, device, time, x, y)
                })
            })
        });
    }

    /// Ends a drag that cannot go on.
    pub(in crate::server) fn drag_abort(&mut self) {
        let Some(drag) = &self.shared.dnd.held else {
            return;
        };
        let giver = drag.from.giver();
        self.drag_off();
        self.let_go();
        if let Some(giver) = giver {
            self.answer(giver, Reply::Cancelled);
        }
    }

    /// Leaves whatever the drag is over.
    pub(super) fn drag_off(&mut self) {
        let Some(drag) = &mut self.shared.dnd.held else {
            return;
        };
        let giver = drag.from.giver();
        if let Some(over) = drag.over.take() {
            self.on_client(over.client, |cx| cx.drag_leave(&over.offers));
            if let Some(giver) = giver.filter(|_| over.accepted) {
                self.answer(giver, Reply::Target(None));
            }
        }
    }

    /// The client and surface a drag is over.
    pub(in crate::server) fn dragged_onto(&self) -> Option<(ClientId, u32)> {
        let over = self.shared.dnd.held.as_ref()?.over.as_ref()?;
        Some((over.client, over.surface))
    }

    /// The last button was let go, or the host says so: drop, if the target
    /// took it.
    pub(in crate::server) fn drag_release(&mut self) {
        let Some(drag) = &self.shared.dnd.held else {
            return;
        };
        let giver = drag.from.giver();
        let taken = drag
            .over
            .clone()
            .filter(|over| giver.is_none() || (over.accepted && over.action != dnd_action::NONE));
        match taken {
            Some(over) => {
                self.let_go();
                self.on_client(over.client, |cx| {
                    cx.data_devices(|cx, device| {
                        cx.send(device, |out| wl_data_device::ev::drop(out, device))
                    })
                });
                if let Some(from) = giver {
                    if let Giver::Client { client, source } = from {
                        self.report(client, source, Told::Performed);
                    }
                    self.shared.dnd.dropped = Some(Dropped {
                        from,
                        client: over.client,
                        offers: over.offers,
                    });
                }
            }
            None => {
                self.drag_off();
                self.let_go();
                if let Some(giver) = giver {
                    self.answer(giver, Reply::Cancelled);
                }
            }
        }
    }

    /// A source, or a whole client, is gone: so is what depended on it.
    pub(in crate::server) fn drag_gone(&mut self, client: ClientId, source: Option<u32>) {
        match source {
            Some(source) => self.shared.dnd_actions.forget(Selection { client, source }),
            None => self.shared.dnd_actions.forget_client(client),
        }
        self.exported_gone(client, source);
        let held = self.shared.dnd.held.as_ref();
        let ended = held.is_some_and(|d| match d.from {
            From::Client {
                client: origin,
                source: of,
            } => origin == client && source.is_none_or(|s| of == Some(s)),
            From::Host { .. } => false,
        });
        if ended {
            self.drag_off();
            self.let_go();
        }
        if let (None, Some(drag)) = (source, &mut self.shared.dnd.held) {
            drag.over.take_if(|o| o.client == client);
        }
        let began = |giver: Giver| match giver {
            Giver::Client {
                client: origin,
                source: of,
            } => origin == client && source.is_none_or(|s| of == s),
            Giver::Host => false,
        };
        let dropped = self
            .shared
            .dnd
            .dropped
            .take_if(|d| began(d.from) || (source.is_none() && d.client == client));
        // The target left before finishing.
        if let Some(d) = dropped.filter(|d| !began(d.from)) {
            self.answer(d.from, Reply::Cancelled);
        }
    }

    /// Passes on to drag sources what their targets said.
    pub(in crate::server) fn serve_drag(&mut self) {
        for (giver, reply) in std::mem::take(&mut self.shared.dnd_replies) {
            self.answer(giver, reply);
        }
    }
}
