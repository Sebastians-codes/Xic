//! Drag and drop. Between xic's clients: while a button that started it is
//! held, the pointer is the drag's, the surface under it is offered what is
//! dragged, and the icon, if one was named, goes with the pointer. Across
//! nested xic's window the host takes part, as `host` has it.

use wire::codec::{Error, Out};
use wire::proto::wl_data_device_manager::dnd_action;
use wire::proto::{Iface, wl_data_device, wl_data_offer, wl_data_source};

use super::{Board, ClientId, Cx, Data, Fault, Object, Origin, Selection};
use crate::surface::SurfaceId;

/// `action` events and `dnd_finished` arrived in this version.
const WITH_ACTIONS: u32 = 3;

#[derive(Debug)]
pub struct Drag {
    from: From,
    over: Option<Over>,
    /// The origin's surface drawn at the pointer.
    icon: Option<SurfaceId>,
    /// The pointer on the monitor, while it is on it.
    at: Option<(i32, i32)>,
}

/// The surface a drag is over, and what its client answered.
#[derive(Debug, Clone)]
struct Over {
    client: ClientId,
    surface: u32,
    /// Where in it the drag last was.
    at: (i32, i32),
    /// One per data device.
    offers: Vec<u32>,
    accepted: bool,
    action: u32,
}

/// Whose drag it is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum From {
    /// A client's of ours; without a source it stays within that client.
    Client {
        client: ClientId,
        source: Option<u32>,
    },
    /// The host's, with the types it offers and the actions it allows.
    Host { types: Vec<String>, actions: u32 },
}

/// Whom what becomes of a drag is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Giver {
    /// A source of ours.
    Client {
        client: ClientId,
        source: u32,
    },
    Host,
}

impl From {
    fn giver(&self) -> Option<Giver> {
        match *self {
            From::Client { client, source } => {
                source.map(|source| Giver::Client { client, source })
            }
            From::Host { .. } => Some(Giver::Host),
        }
    }

    /// The client it began in, if one of ours.
    fn client(&self) -> Option<ClientId> {
        match *self {
            From::Client { client, .. } => Some(client),
            From::Host { .. } => None,
        }
    }
}

/// A drop whose contents are still being fetched.
#[derive(Debug)]
pub struct Dropped {
    from: Giver,
    client: ClientId,
    offers: Vec<u32>,
}

#[derive(Debug, Default)]
pub struct Dnd {
    held: Option<Drag>,
    dropped: Option<Dropped>,
    /// A drag of a client's that the host has taken over.
    exported: Option<Selection>,
    /// How many drags of the host's there have been: only the latest one's
    /// offers can be read.
    host_drags: u32,
    /// The action the host settled for its latest drag.
    settled: u32,
    /// A request for a held press that waits for its answer.
    pub(crate) asked: Option<press::Asked>,
}

impl Dnd {
    pub(super) fn host_drags(&self) -> u32 {
        self.host_drags
    }
}

/// The one action both sides can do, the preferred one if it is among them.
pub fn agree(source: u32, offer: u32, preferred: u32) -> u32 {
    let both = source & offer;
    if both & preferred != 0 {
        return preferred;
    }
    [dnd_action::COPY, dnd_action::MOVE, dnd_action::ASK]
        .into_iter()
        .find(|a| both & a != 0)
        .unwrap_or(dnd_action::NONE)
}

impl Cx<'_> {
    /// Whether a drag may start: this client holds the button whose press
    /// this serial was.
    pub fn may_drag(&self, serial: u32) -> bool {
        let seat = &self.shared.seat;
        let held = !seat.buttons.is_empty() && seat.press == Some((self.client, serial));
        let over = seat.pointer.map(|u| u.hit.client) == Some(self.client);
        held && over && self.shared.dnd.held.is_none()
    }

    pub fn start_drag(
        &mut self,
        source: Option<u32>,
        icon: Option<SurfaceId>,
    ) -> Result<(), Fault> {
        let under = self.shared.seat.pointer.take();
        // Another's window hears it left from whoever asked for its press.
        if let Some(under) = under.filter(|u| u.hit.client == self.client) {
            self.pointer_crossed(under, false)?;
        }
        self.set_cursor(super::Cursor::Default);
        if let Some(icon) = icon {
            self.icon_in_sight(icon, true);
        }
        let on_monitor = |u: super::Under| {
            let (x, y) = u.hit.origin;
            (x.saturating_add(u.at.0), y.saturating_add(u.at.1))
        };
        let from = From::Client {
            client: self.client,
            source,
        };
        self.shared.dnd.held = Some(Drag {
            from,
            over: None,
            icon,
            at: under.map(on_monitor),
        });
        self.shared.changed = true;
        Ok(())
    }

    /// An icon is in sight while it is dragged, so it gets its frame
    /// callbacks. Where it lies from the pointer counts from the drag's start.
    pub(super) fn icon_in_sight(&mut self, icon: SurfaceId, shown: bool) {
        if let Some(s) = self.resources.surfaces.get_mut(icon) {
            if shown {
                s.current.offset = (0, 0);
            }
            s.shown = shown;
        }
    }

    fn version(&self, object: u32) -> u32 {
        self.objects.get(object).map_or(1, |o| o.version)
    }

    /// Whether this is an offer of the drag now over this client.
    fn dragged_over(&self, offer: u32) -> bool {
        let over = self.shared.dnd.held.as_ref().and_then(|d| d.over.as_ref());
        over.is_some_and(|o| o.client == self.client && o.offers.contains(&offer))
    }
}

/// Something the drag's source is told, if it is still there.
pub(super) enum Told<'a> {
    Target(Option<&'a str>),
    Action(u32),
    Performed,
    Finished,
    Cancelled,
}

impl Cx<'_> {
    pub(super) fn tell_source(&mut self, source: u32, what: Told<'_>) -> Result<(), Fault> {
        if !matches!(self.resources.data(source), Data::Source(..)) {
            return Ok(());
        }
        let new = self.version(source) >= WITH_ACTIONS;
        self.send(source, |out| match what {
            Told::Target(kind) => wl_data_source::ev::target(out, source, kind),
            Told::Cancelled => wl_data_source::ev::cancelled(out, source),
            Told::Action(action) if new => wl_data_source::ev::action(out, source, action),
            Told::Performed if new => wl_data_source::ev::dnd_drop_performed(out, source),
            Told::Finished if new => wl_data_source::ev::dnd_finished(out, source),
            Told::Action(_) | Told::Performed | Told::Finished => Ok(()),
        })
    }

    pub(super) fn data_devices(
        &mut self,
        mut send: impl FnMut(&mut Self, u32) -> Result<(), Fault>,
    ) -> Result<(), Fault> {
        self.each(
            |d| matches!(d, Data::Device(Board::Clipboard)),
            |cx, device, _| send(cx, device),
        )
    }

    /// Offers the drag to each data device and enters the surface.
    pub(super) fn drag_enter(
        &mut self,
        surface: u32,
        at: (i32, i32),
        from: Option<(Origin, &[String], u32)>,
    ) -> Result<Vec<u32>, Fault> {
        let mut offers = Vec::new();
        let serial = self.shared.next_serial();
        let (x, y) = (fixed(at.0), fixed(at.1));
        self.data_devices(|cx, device| {
            let version = cx.version(device);
            let object = Object {
                iface: Iface::WlDataOffer,
                version,
            };
            let offer = from.and_then(|f| Some((cx.objects.create(object)?, f)));
            if let Some((id, (origin, types, actions))) = offer {
                let data = Data::Offer(Board::Clipboard, origin);
                cx.resources.set(id, data);
                cx.send(device, |out| {
                    wl_data_device::ev::data_offer(out, device, id)
                })?;
                for kind in types {
                    cx.send(id, |out| wl_data_offer::ev::offer(out, id, kind))?;
                }
                if version >= WITH_ACTIONS {
                    cx.send(id, |out| {
                        wl_data_offer::ev::source_actions(out, id, actions)
                    })?;
                }
                offers.push(id);
            }
            let id = offer.map(|o| o.0);
            cx.send(device, |out| {
                wl_data_device::ev::enter(out, device, serial, surface, x, y, id)
            })
        })?;
        Ok(offers)
    }

    pub(super) fn drag_leave(&mut self, offers: &[u32]) -> Result<(), Fault> {
        for &offer in offers {
            if let Some(data @ Data::Offer(..)) = self.resources.data_mut(offer) {
                *data = Data::Offer(Board::Clipboard, Origin::Gone);
            }
        }
        self.data_devices(|cx, device| {
            cx.send(device, |out| wl_data_device::ev::leave(out, device))
        })
    }

    /// `wl_data_offer.accept`.
    pub fn drag_accept(&mut self, offer: u32, kind: Option<&str>) {
        if !self.dragged_over(offer) {
            return;
        }
        let Some(drag) = &mut self.shared.dnd.held else {
            return;
        };
        if let Some(over) = &mut drag.over {
            over.accepted = kind.is_some();
        }
        if let Some(giver) = drag.from.giver() {
            let kind = kind.map(str::to_owned);
            self.shared.dnd_replies.push((giver, Reply::Target(kind)));
        }
    }

    /// An event of an offer, which knows of actions only from version 3 on.
    pub(super) fn tell_offer(
        &mut self,
        offer: u32,
        write: impl FnOnce(&mut Out) -> Result<(), Error>,
    ) -> Result<(), Fault> {
        match matches!(self.resources.data(offer), Data::Offer(..))
            && self.version(offer) >= WITH_ACTIONS
        {
            true => self.send(offer, write),
            false => Ok(()),
        }
    }

    /// Whether this offer is of a drag of the host's dropped on this client.
    fn dropped_by_host(&self, offer: u32) -> bool {
        let dropped = self.shared.dnd.dropped.as_ref();
        dropped.is_some_and(|d| {
            d.from == Giver::Host && d.client == self.client && d.offers.contains(&offer)
        })
    }

    /// `wl_data_offer.set_actions`.
    pub fn drag_actions(&mut self, offer: u32, actions: u32, preferred: u32) -> Result<(), Fault> {
        // After a drop that asked, the client names the action it takes; the
        // host settles it.
        if self.dropped_by_host(offer) {
            let wished = Reply::Wished { actions, preferred };
            self.shared.dnd_replies.push((Giver::Host, wished));
            return Ok(());
        }
        if !self.dragged_over(offer) {
            return Ok(());
        }
        let Some(drag) = &mut self.shared.dnd.held else {
            return Ok(());
        };
        let (Some(over), Some(giver)) = (&mut drag.over, drag.from.giver()) else {
            return Ok(());
        };
        let offered = match (self.resources.data(offer), &drag.from) {
            (Data::Offer(_, Origin::Drag(from)), _) => self.shared.dnd_actions.of(*from),
            (Data::Offer(_, Origin::HostDrag(_)), From::Host { actions, .. }) => *actions,
            _ => return Ok(()),
        };
        // The host settles it for its own drags: it hears what is wished.
        if giver == Giver::Host {
            let wished = Reply::Wished { actions, preferred };
            self.shared.dnd_replies.push((giver, wished));
        }
        // The host says nothing anew over another surface that can do what
        // it had settled.
        let settled = self.shared.dnd.settled;
        let agreed = match giver == Giver::Host && actions & settled != 0 {
            true => settled,
            false => agree(offered, actions, preferred),
        };
        if agreed == over.action {
            return Ok(());
        }
        over.action = agreed;
        if giver != Giver::Host {
            self.shared.dnd_replies.push((giver, Reply::Action(agreed)));
        }
        self.send(offer, |out| wl_data_offer::ev::action(out, offer, agreed))
    }

    /// `wl_data_offer.finish`: only for what was dropped here.
    pub fn drag_finish(&mut self, offer: u32) -> Result<(), Fault> {
        let ours = self.shared.dnd.dropped.as_ref();
        if !ours.is_some_and(|d| d.client == self.client && d.offers.contains(&offer)) {
            let code = wl_data_offer::error::INVALID_FINISH;
            return Err(Fault::protocol(offer, code, "nothing was dropped"));
        }
        if let Some(done) = self.shared.dnd.dropped.take() {
            self.shared.dnd_replies.push((done.from, Reply::Finished));
        }
        Ok(())
    }

    /// An offer dropped here and destroyed unfinished: the drag failed. From
    /// before version 3 nobody finishes, and it counts as done.
    pub fn drag_offer_destroyed(&mut self, offer: u32) {
        let ours = self.shared.dnd.dropped.as_ref();
        if ours.is_some_and(|d| d.client == self.client && d.offers.contains(&offer)) {
            let reply = match self.version(offer) >= WITH_ACTIONS {
                true => Reply::Cancelled,
                false => Reply::Finished,
            };
            if let Some(done) = self.shared.dnd.dropped.take() {
                self.shared.dnd_replies.push((done.from, reply));
            }
        }
    }
}

/// What a request of the target means for the source's client.
#[derive(Debug)]
pub enum Reply {
    Target(Option<String>),
    Action(u32),
    /// What the target can do and would rather: for a drag of the host's.
    Wished {
        actions: u32,
        preferred: u32,
    },
    Finished,
    Cancelled,
}

/// The actions each drag source allows.
#[derive(Debug, Default)]
pub struct Actions(Vec<(Selection, u32)>);

impl Actions {
    pub fn set(&mut self, source: Selection, actions: u32) {
        self.forget(source);
        self.0.push((source, actions));
    }

    /// A source that never said can only be copied from.
    pub fn of(&self, source: Selection) -> u32 {
        let found = self.0.iter().find(|a| a.0 == source);
        found.map_or(dnd_action::COPY, |a| a.1)
    }

    pub fn forget(&mut self, source: Selection) {
        self.0.retain(|a| a.0 != source);
    }

    fn forget_client(&mut self, client: ClientId) {
        self.0.retain(|a| a.0.client != client);
    }
}

fn fixed(whole: i32) -> wire::codec::Fixed {
    wire::codec::Fixed(whole.saturating_mul(256))
}

mod host;
mod pointer;
mod press;

pub use host::{DragIcon, HostDrag};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_the_preferred_action_both_can_do_else_copy_before_move() {
        let (copy, moved) = (dnd_action::COPY, dnd_action::MOVE);
        assert_eq!(agree(copy | moved, copy | moved, moved), moved);
        assert_eq!(agree(copy | moved, copy | moved, 0), copy);
        assert_eq!(agree(moved, copy | moved, copy), moved);
    }

    #[test]
    fn rejects_an_action_one_side_cannot_do() {
        assert_eq!(
            agree(dnd_action::COPY, dnd_action::MOVE, dnd_action::MOVE),
            0
        );
    }
}
