//! The fake host's clipboard, and what it is shown as a cursor.

use std::os::fd::OwnedFd;

use wire::codec::{Args, Error};
use wire::proto::{
    Iface, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source, wl_keyboard,
    wl_pointer,
};

use super::Host;

/// The id the host names its offer with.
pub const OFFER: u32 = 0xff00_0000;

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
                // Its id stays taken: anything more sent to it is a mistake.
                wl_data_source::Request::Destroy => {
                    assert!(!self.sharing.destroyed.contains(&id), "destroyed twice");
                    self.sharing.destroyed.push(id);
                }
                _ => {}
            },
            Iface::WlDataDevice => {
                if let wl_data_device::Request::SetSelection { source, serial } =
                    wl_data_device::Request::parse(opcode, args)?
                {
                    self.sharing.selected = source;
                    self.sharing.serial = serial;
                }
            }
            Iface::WlDataOffer => {
                if let wl_data_offer::Request::Receive { mime_type, fd } =
                    wl_data_offer::Request::parse(opcode, args)?
                {
                    self.sharing.receives.push((mime_type.to_owned(), fd));
                }
            }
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

    /// Something on the host copies something of this type.
    pub fn copy(&mut self, kind: &str) {
        let device = self.sharing.device;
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
