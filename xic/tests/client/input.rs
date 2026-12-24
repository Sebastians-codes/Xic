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

/// When input was said to have happened, and in how many frames it came.
#[derive(Default)]
pub struct Timed {
    /// The times of keys, motion, buttons, scrolls and their stops.
    pub at: Vec<u32>,
    pub frames: usize,
}

impl Timed {
    pub fn note(&mut self, iface: Iface, opcode: u16, body: &[u8]) {
        let word = match (iface, opcode) {
            // After its serial.
            (Iface::WlKeyboard | Iface::WlPointer, 3) => 1,
            (Iface::WlPointer, 2 | 4 | 7) => 0,
            (Iface::WlPointer, 5) => return self.frames += 1,
            _ => return,
        };
        let words = body.as_chunks::<4>().0;
        self.at.push(u32::from_ne_bytes(words[word]));
    }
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
            wl_pointer::Event::Button {
                button,
                state,
                serial,
                ..
            } => Some(Seen::Button {
                serial,
                code: button,
                pressed: state == wl_pointer::button_state::PRESSED,
            }),
            wl_pointer::Event::AxisValue120 { value120, .. } => Some(Seen::Clicks(value120)),
            wl_pointer::Event::AxisSource { axis_source } => Some(Seen::Source(axis_source)),
            wl_pointer::Event::AxisStop { axis, .. } => Some(Seen::Stopped {
                horizontal: axis == wl_pointer::axis::HORIZONTAL_SCROLL,
            }),
            wl_pointer::Event::Axis { axis, value, .. } => Some(Seen::Axis {
                horizontal: axis == wl_pointer::axis::HORIZONTAL_SCROLL,
                value: value.0,
            }),
            _ => None,
        },
        Iface::WlDataDevice => data_device(opcode, args),
        Iface::WlDataOffer => match wl_data_offer::Event::parse(opcode, args).unwrap() {
            wl_data_offer::Event::Offer { mime_type } => Some(Seen::Offered {
                offer: object,
                kind: mime_type.to_owned(),
            }),
            wl_data_offer::Event::SourceActions { source_actions } => {
                Some(Seen::SourceActions(source_actions))
            }
            wl_data_offer::Event::Action { dnd_action } => Some(Seen::Action(object, dnd_action)),
        },
        other => super::extra::parse(other, object, opcode, args),
    }
}

fn data_device(opcode: u16, args: &mut Args<'_, '_>) -> Option<Seen> {
    Some(match wl_data_device::Event::parse(opcode, args).unwrap() {
        wl_data_device::Event::DataOffer { id } => Seen::Introduced(id, Iface::WlDataOffer),
        wl_data_device::Event::Selection { id } => Seen::Selection(id),
        wl_data_device::Event::Enter {
            surface, x, y, id, ..
        } => Seen::DragEnter {
            surface,
            at: (whole(x), whole(y)),
            offer: id,
        },
        wl_data_device::Event::Motion { x, y, .. } => Seen::DragMotion(whole(x), whole(y)),
        wl_data_device::Event::Leave => Seen::DragLeave,
        wl_data_device::Event::Drop => Seen::Dropped,
    })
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
        wl_data_source::Event::Target { mime_type } => {
            Some(Seen::Target(mime_type.map(str::to_owned)))
        }
        wl_data_source::Event::Action { dnd_action } => Some(Seen::Action(object, dnd_action)),
        wl_data_source::Event::DndDropPerformed => Some(Seen::Performed(object)),
        wl_data_source::Event::DndFinished => Some(Seen::Finished(object)),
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

/// What a clipboard tool hears.
pub fn control(
    iface: Iface,
    object: u32,
    message: &mut Message<'_>,
    fds: &mut Vec<OwnedFd>,
) -> Option<Seen> {
    use wire::proto::{
        ext_data_control_device_v1 as device, ext_data_control_offer_v1 as offer,
        ext_data_control_source_v1 as source,
    };
    let (opcode, args) = (message.opcode, &mut message.args);
    match iface {
        Iface::ExtDataControlSourceV1 => match source::Event::parse(opcode, args).unwrap() {
            source::Event::Send { mime_type, fd } => {
                fds.push(fd);
                Some(Seen::Send {
                    source: object,
                    kind: mime_type.to_owned(),
                })
            }
            source::Event::Cancelled => Some(Seen::Cancelled(object)),
        },
        Iface::ExtDataControlOfferV1 => match offer::Event::parse(opcode, args).unwrap() {
            offer::Event::Offer { mime_type } => Some(Seen::Offered {
                offer: object,
                kind: mime_type.to_owned(),
            }),
        },
        _ => match device::Event::parse(opcode, args).unwrap() {
            device::Event::DataOffer { id } => {
                Some(Seen::Introduced(id, Iface::ExtDataControlOfferV1))
            }
            device::Event::Selection { id } => Some(Seen::Selection(id)),
            device::Event::PrimarySelection { id } => Some(Seen::Primary(id)),
            _ => None,
        },
    }
}
