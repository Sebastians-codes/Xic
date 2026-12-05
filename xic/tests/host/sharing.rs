//! The fake host's clipboard and drags, and what it is shown as a cursor.

use std::os::fd::OwnedFd;

use wire::codec::{Args, Error, Fixed, Out};
use wire::proto::{
    Iface, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_keyboard,
    wl_pointer,
};

use super::Host;

/// The id the host names its offer with.
pub const OFFER: u32 = 0xff00_0000;
/// The serial of the host's drag coming onto the window.
pub const ENTERED: u32 = 90;

/// What xic did with the offers of the host's drags, and the drag it started.
#[derive(Default)]
pub struct Drags {
    /// The offer of the latest drag over the window, and whether it dropped.
    offer: u32,
    dropped: bool,
    /// `wl_data_offer.accept`: offer, serial and type.
    pub accepts: Vec<(u32, u32, Option<String>)>,
    /// `wl_data_offer.set_actions`: offer, actions and preferred.
    pub wishes: Vec<(u32, u32, u32)>,
    pub finished: Vec<u32>,
    pub destroyed: Vec<u32>,
    /// `wl_data_device.start_drag`: source, origin, icon and serial.
    pub started: Vec<(Option<u32>, u32, Option<u32>, u32)>,
    /// What the source allows.
    pub allowed: Option<u32>,
}

#[derive(Default)]
pub struct Sharing {
    pub device: u32,
    /// Our source and the types xic offered on it.
    pub source: u32,
    pub types: Vec<String>,
    /// The source set as the selection, if any.
    pub selected: Option<u32>,
    /// The serial that was set with.
    pub serial: u32,
    pub destroyed: Vec<u32>,
    /// What was asked of the host's offer: type and where to write.
    pub receives: Vec<(String, OwnedFd)>,
    pub drags: Drags,
    /// The latest `wl_pointer.set_cursor`: surface and hotspot.
    pub cursor: Option<(Option<u32>, i32, i32)>,
}

impl Host {
    pub(super) fn sharing_request(
        &mut self,
        iface: Iface,
        id: u32,
        opcode: u16,
        args: &mut Args<'_, '_>,
    ) -> Result<(), Error> {
        match iface {
            Iface::WlDataDeviceManager => {
                use wl_data_device_manager::Request as R;
                match R::parse(opcode, args)? {
                    R::CreateDataSource { id } => {
                        self.sharing.source = id;
                        self.sharing.types.clear();
                        self.add(id, Iface::WlDataSource);
                    }
                    R::GetDataDevice { id, .. } => {
                        self.sharing.device = id;
                        self.add(id, Iface::WlDataDevice);
                    }
                    R::Release => panic!("not at version 4"),
                }
            }
            Iface::WlDataSource => match wl_data_source::Request::parse(opcode, args)? {
                wl_data_source::Request::Offer { mime_type } => {
                    self.sharing.types.push(mime_type.to_owned());
                }
                wl_data_source::Request::Destroy => self.sharing.destroyed.push(id),
                wl_data_source::Request::SetActions { dnd_actions } => {
                    self.sharing.drags.allowed = Some(dnd_actions);
                }
            },
            Iface::WlDataDevice => match wl_data_device::Request::parse(opcode, args)? {
                wl_data_device::Request::SetSelection { source, serial } => {
                    self.sharing.selected = source;
                    self.sharing.serial = serial;
                }
                wl_data_device::Request::StartDrag {
                    source,
                    origin,
                    icon,
                    serial,
                } => {
                    let started = (source, origin, icon, serial);
                    self.sharing.drags.started.push(started);
                }
                wl_data_device::Request::Release => {}
            },
            Iface::WlDataOffer => self.offer_request(id, opcode, args)?,
            _ => {
                if let wl_pointer::Request::SetCursor {
                    surface,
                    hotspot_x,
                    hotspot_y,
                    ..
                } = wl_pointer::Request::parse(opcode, args)?
                {
                    self.sharing.cursor = Some((surface, hotspot_x, hotspot_y));
                }
            }
        }
        Ok(())
    }

    fn offer_request(
        &mut self,
        id: u32,
        opcode: u16,
        args: &mut Args<'_, '_>,
    ) -> Result<(), Error> {
        use wl_data_offer::Request as R;
        let drags = &mut self.sharing.drags;
        match R::parse(opcode, args)? {
            R::Receive { mime_type, fd } => {
                self.sharing.receives.push((mime_type.to_owned(), fd));
            }
            R::Accept { serial, mime_type } => {
                let kind = mime_type.map(str::to_owned);
                drags.accepts.push((id, serial, kind));
            }
            R::SetActions {
                dnd_actions,
                preferred_action,
            } => drags.wishes.push((id, dnd_actions, preferred_action)),
            R::Finish => {
                let accepted = drags.accepts.iter().rfind(|a| a.0 == id);
                let taken = accepted.is_some_and(|a| a.2.is_some());
                if id == drags.offer && drags.dropped && taken {
                    drags.finished.push(id);
                } else {
                    let code = wl_data_offer::error::INVALID_FINISH;
                    self.rules.violate(id, code, "finished what was not taken");
                }
            }
            R::Destroy => drags.destroyed.push(id),
        }
        Ok(())
    }

    /// A drag of the host's comes onto xic's window.
    pub fn drag_enter(&mut self, offer: u32, (x, y): (i32, i32), kind: &str, actions: u32) {
        let (device, surface) = (self.sharing.device, self.surface);
        let version = self.rules.get(device).expect("a data device").version;
        self.rules.offer(offer, Iface::WlDataOffer, version);
        (self.sharing.drags.offer, self.sharing.drags.dropped) = (offer, false);
        self.send(|out| {
            wl_data_device::ev::data_offer(out, device, offer)?;
            wl_data_offer::ev::offer(out, offer, kind)?;
            wl_data_offer::ev::source_actions(out, offer, actions)?;
            let at = (Fixed(x * 256), Fixed(y * 256));
            wl_data_device::ev::enter(out, device, ENTERED, surface, at.0, at.1, Some(offer))
        });
    }

    pub fn drag_motion(&mut self, x: i32, y: i32) {
        let device = self.sharing.device;
        let (x, y) = (Fixed(x * 256), Fixed(y * 256));
        self.send(|out| wl_data_device::ev::motion(out, device, 0, x, y));
    }

    pub fn drag_leave(&mut self) {
        let device = self.sharing.device;
        self.send(|out| wl_data_device::ev::leave(out, device));
    }

    pub fn drag_drop(&mut self) {
        let device = self.sharing.device;
        self.sharing.drags.dropped = true;
        self.send(|out| wl_data_device::ev::drop(out, device));
    }

    /// The action the host settles for its drag.
    pub fn drag_settle(&mut self, action: u32) {
        let offer = self.sharing.drags.offer;
        self.send(|out| wl_data_offer::ev::action(out, offer, action));
    }

    /// What the host tells the source of a drag xic started.
    pub fn source_says(&mut self, said: impl FnOnce(&mut Out, u32) -> Result<(), Error>) {
        let source = self.sharing.source;
        self.send(|out| said(out, source));
    }

    pub fn button(&mut self, serial: u32, pressed: bool) {
        let pointer = self.pointer;
        let state = u32::from(pressed);
        self.send(|out| wl_pointer::ev::button(out, pointer, serial, 0, 0x110, state));
    }

    /// Something on the host copies something of this type.
    pub fn copy(&mut self, kind: &str) {
        let device = self.sharing.device;
        let version = self.rules.get(device).expect("a data device").version;
        self.rules.offer(OFFER, Iface::WlDataOffer, version);
        self.send(|out| {
            wl_data_device::ev::data_offer(out, device, OFFER)?;
            wl_data_offer::ev::offer(out, OFFER, kind)?;
            wl_data_device::ev::selection(out, device, Some(OFFER))
        });
    }

    /// The host gives our window the keyboard.
    pub fn enter_keyboard(&mut self, serial: u32) {
        let (keyboard, surface) = (self.keyboard, self.surface);
        self.send(|out| wl_keyboard::ev::enter(out, keyboard, serial, surface, &[]));
    }

    /// The host is done with a source of ours.
    pub fn cancel(&mut self, source: u32) {
        self.send(|out| wl_data_source::ev::cancelled(out, source));
    }

    /// A paste on the host of what xic offered.
    pub fn paste(&mut self, kind: &str, into: OwnedFd) {
        let source = self.sharing.source;
        self.send(|out| wl_data_source::ev::send(out, source, kind, into));
    }
}
