//! A drag's way across the screen: its icon, what it is over, the drop, and
//! its end.

use wire::proto::wl_data_device;
use wire::proto::wl_data_device_manager::dnd_action;

use super::{Dropped, Over, Reply, Told, fixed};
use crate::render::scene::Element;
use crate::server::{ClientId, Data, Hit, Selection, Server};

impl Server {
    pub fn dragging(&self) -> bool {
        self.shared.dnd.held.is_some()
    }

    fn report(&mut self, client: ClientId, source: u32, what: Told<'_>) {
        self.on_client(client, |cx| cx.tell_source(source, what));
    }

    /// Appends what is being dragged: its icon, at the pointer moved by
    /// however the icon's commits moved it.
    pub(in crate::server) fn compose_drag_icon(&self, out: &mut Vec<Element>) {
        let Some(drag) = &self.shared.dnd.held else {
            return;
        };
        let found = drag.icon.zip(drag.at).zip(self.client(drag.origin));
        let Some(((icon, (x, y)), client)) = found else {
            return;
        };
        if let Some(surface) = client.resources.surfaces.get(icon) {
            let (dx, dy) = surface.current.offset;
            let origin = (x.saturating_add(dx), y.saturating_add(dy));
            self.compose_tree(drag.origin, client, icon, origin, out);
        }
    }

    /// The drag is over: its icon leaves the screen.
    fn let_go(&mut self) {
        let Some(drag) = self.shared.dnd.held.take() else {
            return;
        };
        if let Some(icon) = drag.icon {
            self.on_client(drag.origin, |cx| {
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
        let (origin, source) = (drag.origin, drag.source);
        let hit = hit.filter(|h| source.is_some() || h.client == origin);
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
        let offered = source.and_then(|source| {
            let selection = Selection {
                client: origin,
                source,
            };
            match self.client(origin)?.resources.data(source) {
                Data::Source(_, types) => Some((selection, types.clone())),
                _ => None,
            }
        });
        let actions = offered
            .as_ref()
            .map_or(0, |o| self.shared.dnd_actions.of(o.0));
        let at = (x - hit.origin.0, y - hit.origin.1);
        let mut offers = Vec::new();
        self.on_client(hit.client, |cx| {
            if cx.resources.surface(hit.surface).is_some() {
                let from = offered.as_ref().map(|(s, t)| (*s, t.as_slice(), actions));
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

    fn drag_motion(&mut self, client: ClientId, at: (i32, i32)) {
        let time = self.shared.now.as_millis() as u32;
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
        let (origin, source) = (drag.origin, drag.source);
        self.drag_off();
        self.let_go();
        if let Some(source) = source {
            self.report(origin, source, Told::Cancelled);
        }
    }

    /// Leaves whatever the drag is over.
    fn drag_off(&mut self) {
        let Some(drag) = &mut self.shared.dnd.held else {
            return;
        };
        let (origin, source) = (drag.origin, drag.source);
        if let Some(over) = drag.over.take() {
            self.on_client(over.client, |cx| cx.drag_leave(&over.offers));
            if let Some(source) = source.filter(|_| over.accepted) {
                self.report(origin, source, Told::Target(None));
            }
        }
    }

    /// The last button was let go: drop, if the target took it.
    pub(in crate::server) fn drag_release(&mut self) {
        let Some(drag) = &self.shared.dnd.held else {
            return;
        };
        let (origin, source) = (drag.origin, drag.source);
        let taken = drag
            .over
            .clone()
            .filter(|over| source.is_none() || (over.accepted && over.action != dnd_action::NONE));
        match taken {
            Some(over) => {
                self.let_go();
                self.on_client(over.client, |cx| {
                    cx.data_devices(|cx, device| {
                        cx.send(device, |out| wl_data_device::ev::drop(out, device))
                    })
                });
                if let Some(source) = source {
                    self.report(origin, source, Told::Performed);
                    self.shared.dnd.dropped = Some(Dropped {
                        origin,
                        source,
                        client: over.client,
                        offers: over.offers,
                    });
                }
            }
            None => {
                self.drag_off();
                self.let_go();
                if let Some(source) = source {
                    self.report(origin, source, Told::Cancelled);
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
        let held = self.shared.dnd.held.as_ref();
        let ended =
            held.is_some_and(|d| d.origin == client && source.is_none_or(|s| d.source == Some(s)));
        if ended {
            self.drag_off();
            self.let_go();
        }
        if let (None, Some(drag)) = (source, &mut self.shared.dnd.held) {
            drag.over.take_if(|o| o.client == client);
        }
        let dropped = self.shared.dnd.dropped.take_if(|d| {
            let from = d.origin == client && source.is_none_or(|s| d.source == s);
            from || (source.is_none() && d.client == client)
        });
        // The target left before finishing.
        if let Some(d) = dropped.filter(|d| d.origin != client) {
            self.report(d.origin, d.source, Told::Cancelled);
        }
    }

    /// Passes on to drag sources what their targets said.
    pub(in crate::server) fn serve_drag(&mut self) {
        for (origin, source, reply) in std::mem::take(&mut self.shared.dnd_replies) {
            let told = match &reply {
                Reply::Target(kind) => Told::Target(kind.as_deref()),
                Reply::Action(action) => Told::Action(*action),
                Reply::Finished => Told::Finished,
                Reply::Cancelled => Told::Cancelled,
            };
            self.report(origin, source, told);
        }
    }
}
