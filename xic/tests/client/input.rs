//! The test client's pointer and clipboard.

use std::os::fd::OwnedFd;

use wire::codec::Args;
use wire::conn::Message;
use wire::proto::{Iface, wl_data_device, wl_data_offer, wl_data_source, wl_pointer};
use wire::proto::{wl_data_device_manager, wl_seat};

use super::{Seen, Shell, TestClient};

fn whole(v: wire::codec::Fixed) -> i32 {
    v.0 / 256
}

pub fn parse(iface: Iface, object: u32, opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    match iface {
        Iface::WlPointer => match wl_pointer::Event::parse(opcode, args).unwrap() {
            wl_pointer::Event::Enter {
                surface,
                surface_x,
                surface_y,
                ..
            } => Some(Seen::Pointed {
                surface,
                at: (whole(surface_x), whole(surface_y)),
            }),
            wl_pointer::Event::Leave { surface, .. } => Some(Seen::Unpointed(surface)),
            wl_pointer::Event::Motion {
                surface_x,
                surface_y,
                ..
            } => Some(Seen::Motion(whole(surface_x), whole(surface_y))),
            wl_pointer::Event::Button { button, state, .. } => Some(Seen::Button {
                code: button,
                pressed: state == wl_pointer::button_state::PRESSED,
            }),
            wl_pointer::Event::Axis { axis, value, .. } => Some(Seen::Axis {
                horizontal: axis == wl_pointer::axis::HORIZONTAL_SCROLL,
                value: value.0,
            }),
            _ => None,
        },
        Iface::WlDataDevice => match wl_data_device::Event::parse(opcode, args).unwrap() {
            wl_data_device::Event::Selection { id } => Some(Seen::Selection(id)),
            _ => None,
        },
        Iface::WlDataOffer => match wl_data_offer::Event::parse(opcode, args).unwrap() {
            wl_data_offer::Event::Offer { mime_type } => Some(Seen::Offered {
                offer: object,
                kind: mime_type.to_owned(),
            }),
            _ => None,
        },
        other => panic!("event from {}", other.name()),
    }
}

pub fn source(object: u32, message: &mut Message<'_>, fds: &mut Vec<OwnedFd>) -> Option<Seen> {
    match wl_data_source::Event::parse(message.opcode, &mut message.args).unwrap() {
        wl_data_source::Event::Send { mime_type, fd } => {
            fds.push(fd);
            Some(Seen::Send {
                source: object,
                kind: mime_type.to_owned(),
            })
        }
        wl_data_source::Event::Cancelled => Some(Seen::Cancelled(object)),
        _ => None,
    }
}

impl TestClient {
    pub fn pointer(&mut self, s: Shell) -> u32 {
        let id = self.new_object(Iface::WlPointer);
        self.send(|out| wl_seat::req::get_pointer(out, s.seat, id));
        id
    }

    /// A bound clipboard: the manager and a device.
    pub fn clipboard(&mut self, s: Shell) -> [u32; 2] {
        let (name, version) = self.global("wl_data_device_manager").unwrap();
        let manager = self.bind(name, "wl_data_device_manager", version);
        let device = self.new_object(Iface::WlDataDevice);
        self.send(|out| wl_data_device_manager::req::get_data_device(out, manager, device, s.seat));
        [manager, device]
    }

    pub fn source(&mut self, manager: u32, types: &[&str]) -> u32 {
        let id = self.new_object(Iface::WlDataSource);
        self.send(|out| wl_data_device_manager::req::create_data_source(out, manager, id));
        for kind in types {
            self.send(|out| wl_data_source::req::offer(out, id, kind));
        }
        id
    }
}
