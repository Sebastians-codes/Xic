//! Drags across our window. The host's own drag over it is passed on, and
//! answered on the offer the host made for it; a client's drag that left the
//! window is started anew on the host, with a source that speaks for the
//! client's.

use std::io;

use wire::proto::{wl_compositor, wl_data_device, wl_data_device_manager};
use wire::proto::{wl_data_offer, wl_data_source, wl_surface};

use super::Nested;
use super::cursor::Picture;
use super::objects::Role;
use crate::server::{Board, DragIcon, HostDrag, HostOrder};

/// Actions, finishing and `dnd_finished` arrived in this version.
const WITH_ACTIONS: u32 = 3;
/// `wl_surface.offset` arrived in this version of `wl_compositor`.
const WITH_OFFSET: u32 = 5;

/// What the host sends of drags.
#[derive(Debug)]
pub enum Heard {
    Enter {
        serial: u32,
        surface: u32,
        at: (i32, i32),
        offer: Option<u32>,
    },
    Motion(i32, i32),
    Leave,
    Drop,
    /// Of an offer: what its drag allows.
    Allows(u32),
    /// Of an offer: the action the host settled.
    Settled(u32),
    /// Of our source.
    Source(HostDrag),
}

pub(super) fn device(event: wl_data_device::Event) -> Option<Heard> {
    use wl_data_device::Event as Said;
    Some(match event {
        Said::Enter {
            serial,
            surface,
            x,
            y,
            id,
        } => Heard::Enter {
            serial,
            surface,
            at: (x.0 >> 8, y.0 >> 8),
            offer: id,
        },
        Said::Motion { x, y, .. } => Heard::Motion(x.0 >> 8, y.0 >> 8),
        Said::Leave => Heard::Leave,
        Said::Drop => Heard::Drop,
        Said::DataOffer { .. } | Said::Selection { .. } => return None,
    })
}

pub(super) fn source(event: wl_data_source::Event<'_>) -> Heard {
    use wl_data_source::Event as Said;
    Heard::Source(match event {
        Said::Target { mime_type } => HostDrag::Target(mime_type.map(str::to_owned)),
        Said::Send { mime_type, fd } => HostDrag::Send {
            kind: mime_type.to_owned(),
            into: fd,
        },
        Said::Cancelled => HostDrag::Cancelled,
        Said::DndDropPerformed => HostDrag::Performed,
        Said::DndFinished => HostDrag::Finished,
        Said::Action { dnd_action } => HostDrag::Action(dnd_action),
    })
}

#[derive(Default)]
pub struct Drags {
    /// The versions of the host's data device manager and compositor.
    pub versions: [u32; 2],
    /// The serial of the host's latest button press: what a drag of ours is
    /// started with.
    pub press: u32,
    /// The host's offer of its drag over our window, and the enter's serial.
    over: Option<(u32, u32)>,
    /// The offer of one dropped on us and not finished with.
    dropped: Option<u32>,
    /// Our source of a drag the host runs for a client of ours.
    source: Option<u32>,
    /// That drag's icon: its surface and what is on it.
    icon: Option<(u32, Picture)>,
    /// What was said, each with the number of events before it.
    pub heard: Vec<(usize, HostDrag)>,
}

impl Nested {
    /// What the host's drags have said since the last call.
    pub fn take_drags(&mut self) -> Vec<(usize, HostDrag)> {
        std::mem::take(&mut self.drags.heard)
    }

    /// Takes one event from `from`, the `after`th of this read.
    pub(super) fn dragged(&mut self, from: u32, heard: Heard, after: usize) -> io::Result<()> {
        let over = self.drags.over.map(|o| o.0);
        let ours = Some(from) == over || Some(from) == self.drags.dropped;
        let said = match heard {
            Heard::Enter {
                serial,
                surface,
                at,
                offer,
            } => self.entered(serial, surface, at, offer)?,
            Heard::Motion(x, y) => over.map(|_| HostDrag::Moved { x, y }),
            Heard::Leave => match self.drags.over.take() {
                Some((offer, _)) => {
                    self.drop_offer(Board::Clipboard, offer)?;
                    Some(HostDrag::Left)
                }
                None => None,
            },
            Heard::Drop => match self.drags.over.take() {
                Some((offer, _)) => {
                    self.drags.dropped = Some(offer);
                    Some(HostDrag::Dropped)
                }
                None => None,
            },
            Heard::Allows(actions) if ours => Some(HostDrag::Allowed(actions)),
            Heard::Allows(actions) => {
                self.offer_allows(from, actions);
                None
            }
            Heard::Settled(action) => ours.then_some(HostDrag::Agreed(action)),
            // A given up source's descriptor is just closed.
            Heard::Source(said) => (self.drags.source == Some(from)).then_some(said),
        };
        self.drags.heard.extend(said.map(|said| (after, said)));
        Ok(())
    }

    fn entered(
        &mut self,
        serial: u32,
        surface: u32,
        (x, y): (i32, i32),
        offer: Option<u32>,
    ) -> io::Result<Option<HostDrag>> {
        // A drag without data is only its own client's.
        let Some(offer) = offer else {
            return Ok(None);
        };
        let Some((types, actions)) = self.claim_offer(offer) else {
            return Ok(None);
        };
        let over = self.drags.over.take().map(|o| o.0);
        for old in [over, self.drags.dropped.take()].into_iter().flatten() {
            self.drop_offer(Board::Clipboard, old)?;
        }
        if surface != self.setup.surface {
            self.drop_offer(Board::Clipboard, offer)?;
            return Ok(None);
        }
        self.drags.over = Some((offer, serial));
        Ok(Some(HostDrag::Entered {
            x,
            y,
            types,
            actions,
        }))
    }

    /// Carries out what xic's clients asked of drags across the window.
    pub(super) fn drag_order(&mut self, order: HostOrder) -> io::Result<()> {
        let with_actions = self.drags.versions[0] >= WITH_ACTIONS;
        let over = self.drags.over;
        let offer = over.map(|o| o.0).or(self.drags.dropped);
        match order {
            HostOrder::DragAccept(kind) => match over {
                Some((offer, serial)) => {
                    self.send(|out| wl_data_offer::req::accept(out, offer, serial, kind.as_deref()))
                }
                None => Ok(()),
            },
            HostOrder::DragActions { actions, preferred } => match offer.filter(|_| with_actions) {
                Some(offer) => {
                    self.send(|out| wl_data_offer::req::set_actions(out, offer, actions, preferred))
                }
                None => Ok(()),
            },
            HostOrder::DragReceive { kind, into } => match offer {
                Some(offer) => {
                    self.send(|out| wl_data_offer::req::receive(out, offer, &kind, into))
                }
                None => Ok(()),
            },
            HostOrder::DragFinish => match self.drags.dropped.take() {
                Some(offer) => {
                    if with_actions {
                        self.send(|out| wl_data_offer::req::finish(out, offer))?;
                    }
                    self.drop_offer(Board::Clipboard, offer)
                }
                None => Ok(()),
            },
            HostOrder::DragAbandon => match self.drags.dropped.take() {
                Some(offer) => self.drop_offer(Board::Clipboard, offer),
                None => Ok(()),
            },
            HostOrder::DragStart {
                types,
                actions,
                icon,
            } => self.start_drag(&types, actions, icon),
            HostOrder::DragEnd => self.end_drag(),
            HostOrder::Own { .. } | HostOrder::Receive { .. } => Ok(()),
        }
    }

    /// Starts a drag on the host for a client's. A host that doesn't take it,
    /// as one without data devices, leaves us the button's release.
    fn start_drag(
        &mut self,
        types: &[String],
        actions: u32,
        icon: Option<DragIcon>,
    ) -> io::Result<()> {
        self.end_drag()?;
        let (manager, device) = self.data_device();
        let press = self.drags.press;
        if device == 0 {
            return Ok(());
        }
        let source = self.objects.add(Role::DragSource)?;
        self.drags.source = Some(source);
        let with_actions = self.drags.versions[0] >= WITH_ACTIONS;
        self.send(|out| {
            wl_data_device_manager::req::create_data_source(out, manager, source)?;
            for kind in types {
                wl_data_source::req::offer(out, source, kind)?;
            }
            if with_actions {
                wl_data_source::req::set_actions(out, source, actions)?;
            }
            Ok(())
        })?;
        let surface = match &icon {
            Some(_) => {
                let surface = self.objects.add(Role::Surface)?;
                let compositor = self.setup.compositor;
                self.send(|out| wl_compositor::req::create_surface(out, compositor, surface))?;
                Some(surface)
            }
            None => None,
        };
        let origin = self.setup.surface;
        self.send(|out| {
            wl_data_device::req::start_drag(out, device, Some(source), origin, surface, press)
        })?;
        match surface.zip(icon) {
            Some((surface, icon)) => self.show_icon(surface, &icon),
            None => Ok(()),
        }
    }

    fn show_icon(&mut self, surface: u32, icon: &DragIcon) -> io::Result<()> {
        let picture = self.picture_buffer(icon.size, &icon.pixels)?;
        let buffer = picture.buffer();
        let ((x, y), (w, h)) = (icon.offset, icon.size);
        let offset = self.drags.versions[1] >= WITH_OFFSET;
        self.drags.icon = Some((surface, picture));
        self.send(|out| {
            let at = if offset { (0, 0) } else { (x, y) };
            wl_surface::req::attach(out, surface, Some(buffer), at.0, at.1)?;
            if offset {
                wl_surface::req::offset(out, surface, x, y)?;
            }
            wl_surface::req::damage_buffer(out, surface, 0, 0, w, h)?;
            wl_surface::req::commit(out, surface)
        })
    }

    /// The drag the host ran for us is over.
    fn end_drag(&mut self) -> io::Result<()> {
        if let Some(source) = self.drags.source.take() {
            self.send(|out| wl_data_source::req::destroy(out, source))?;
        }
        match self.drags.icon.take() {
            Some((surface, picture)) => {
                self.send(|out| wl_surface::req::destroy(out, surface))?;
                self.drop_picture(picture)
            }
            None => Ok(()),
        }
    }
}
