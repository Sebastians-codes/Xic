//! The host's clipboard and primary selection: ours are offered there, and
//! the host's reported. Contents pass by descriptor, never through us.

use std::io;
use std::os::fd::OwnedFd;

use wire::proto::{
    wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source,
    zwp_primary_selection_device_manager_v1 as primary_manager,
    zwp_primary_selection_device_v1 as primary_device,
    zwp_primary_selection_offer_v1 as primary_offer,
    zwp_primary_selection_source_v1 as primary_source,
};

use super::Nested;
use super::objects::Role;
use crate::server::{Board, HostOrder, MOST_TYPES};

/// The most offers whose types we are still collecting.
const MOST_PENDING: usize = 8;

/// What the host's side of the selections has to say.
#[derive(Debug)]
pub enum FromHost {
    Selection {
        board: Board,
        types: Option<Vec<String>>,
    },
    /// It wants what we offered, written into the descriptor.
    Wants {
        board: Board,
        kind: String,
        into: OwnedFd,
    },
}

#[derive(Default)]
pub struct Clipboards {
    /// The host's managers and our devices, by board.
    pub managers: [u32; 2],
    devices: [u32; 2],
    /// Our source, while the host's selection is ours.
    own: [Option<u32>; 2],
    /// The host's offer of its current selection.
    current: [Option<u32>; 2],
    /// Offers announced, their types so far and what a drag of one allows.
    pending: Vec<(u32, Vec<String>, u32)>,
    pub heard: Vec<FromHost>,
}

impl Nested {
    /// Asks for the devices of whatever managers the host has.
    pub(super) fn start_clipboards(&mut self, seat: u32) -> io::Result<()> {
        for board in [Board::Clipboard, Board::Primary] {
            let manager = self.clipboards.managers[board as usize];
            if manager == 0 || seat == 0 || self.clipboards.devices[board as usize] != 0 {
                continue;
            }
            let device = self.objects.add(Role::Device(board))?;
            self.clipboards.devices[board as usize] = device;
            self.send(|out| match board {
                Board::Clipboard => {
                    wl_data_device_manager::req::get_data_device(out, manager, device, seat)
                }
                Board::Primary => primary_manager::req::get_device(out, manager, device, seat),
            })?;
        }
        Ok(())
    }

    /// The host announced an offer; its types follow.
    pub(super) fn offered(&mut self, board: Board, offer: u32) -> io::Result<()> {
        self.objects.adopt(offer, Role::Offer(board))?;
        if self.clipboards.pending.len() == MOST_PENDING {
            let (oldest, ..) = self.clipboards.pending.remove(0);
            self.drop_offer(board, oldest)?;
        }
        self.clipboards.pending.push((offer, Vec::new(), 0));
        Ok(())
    }

    pub(super) fn offer_type(&mut self, offer: u32, kind: String) {
        let found = self.clipboards.pending.iter_mut().find(|p| p.0 == offer);
        if let Some((_, types, _)) = found.filter(|p| p.1.len() < MOST_TYPES) {
            types.push(kind);
        }
    }

    pub(super) fn offer_allows(&mut self, offer: u32, actions: u32) {
        if let Some(found) = self.clipboards.pending.iter_mut().find(|p| p.0 == offer) {
            found.2 = actions;
        }
    }

    /// An announced offer turns out to be this: its types and actions.
    pub(super) fn claim_offer(&mut self, offer: u32) -> Option<(Vec<String>, u32)> {
        let found = self.clipboards.pending.iter().position(|p| p.0 == offer)?;
        let (_, types, actions) = self.clipboards.pending.remove(found);
        Some((types, actions))
    }

    /// The host's data device manager and our device of it.
    pub(super) fn data_device(&self) -> (u32, u32) {
        let at = Board::Clipboard as usize;
        (self.clipboards.managers[at], self.clipboards.devices[at])
    }

    pub(super) fn drop_offer(&mut self, board: Board, offer: u32) -> io::Result<()> {
        self.objects.forget(offer);
        self.send(|out| match board {
            Board::Clipboard => wl_data_offer::req::destroy(out, offer),
            Board::Primary => primary_offer::req::destroy(out, offer),
        })
    }

    /// The host's selection is now `offer`, or nothing.
    pub(super) fn selected(&mut self, board: Board, offer: Option<u32>) -> io::Result<()> {
        let at = board as usize;
        if let Some(old) = self.clipboards.current[at].take() {
            self.drop_offer(board, old)?;
        }
        let types = offer.and_then(|offer| Some(self.claim_offer(offer)?.0));
        // While ours is there, this is our own coming back to us.
        if self.clipboards.own[at].is_some() {
            return match offer {
                Some(echo) => self.drop_offer(board, echo),
                None => Ok(()),
            };
        }
        self.clipboards.current[at] = offer;
        let heard = &mut self.clipboards.heard;
        heard.push(FromHost::Selection { board, types });
        Ok(())
    }

    /// The host replaced our source with another's.
    pub(super) fn cancelled(&mut self, board: Board, source: u32) -> io::Result<()> {
        // A source we gave up is destroyed already, whatever was still on
        // its way from the host.
        if self.clipboards.own[board as usize] != Some(source) {
            return Ok(());
        }
        self.clipboards.own[board as usize] = None;
        self.destroy_source(board, source)
    }

    /// The host wants what a source of ours offered; a given up one's
    /// descriptor is just closed.
    pub(super) fn wanted(&mut self, board: Board, source: u32, kind: String, into: OwnedFd) {
        if self.clipboards.own[board as usize] == Some(source) {
            let wanted = FromHost::Wants { board, kind, into };
            self.clipboards.heard.push(wanted);
        }
    }

    fn destroy_source(&mut self, board: Board, source: u32) -> io::Result<()> {
        self.send(|out| match board {
            Board::Clipboard => wl_data_source::req::destroy(out, source),
            Board::Primary => primary_source::req::destroy(out, source),
        })
    }

    /// Carries out what xic's clients asked of the host's selections.
    pub fn host_order(&mut self, order: HostOrder) -> io::Result<()> {
        match order {
            drag @ (HostOrder::DragAccept(_)
            | HostOrder::DragActions { .. }
            | HostOrder::DragReceive { .. }
            | HostOrder::DragFinish
            | HostOrder::DragAbandon
            | HostOrder::DragStart { .. }
            | HostOrder::DragEnd) => self.drag_order(drag),
            HostOrder::Own { board, types } => self.own_selection(board, types),
            HostOrder::Receive { board, kind, into } => {
                let Some(offer) = self.clipboards.current[board as usize] else {
                    return Ok(());
                };
                self.send(|out| match board {
                    Board::Clipboard => wl_data_offer::req::receive(out, offer, &kind, into),
                    Board::Primary => primary_offer::req::receive(out, offer, &kind, into),
                })
            }
        }
    }

    fn own_selection(&mut self, board: Board, types: Option<Vec<String>>) -> io::Result<()> {
        let at = board as usize;
        let (manager, device) = (self.clipboards.managers[at], self.clipboards.devices[at]);
        if device == 0 {
            return Ok(());
        }
        let old = self.clipboards.own[at].take();
        let serial = self.input_serial;
        if let Some(types) = types {
            let source = self.objects.add(Role::Source(board))?;
            self.send(|out| match board {
                Board::Clipboard => {
                    wl_data_device_manager::req::create_data_source(out, manager, source)?;
                    for kind in &types {
                        wl_data_source::req::offer(out, source, kind)?;
                    }
                    wl_data_device::req::set_selection(out, device, Some(source), serial)
                }
                Board::Primary => {
                    primary_manager::req::create_source(out, manager, source)?;
                    for kind in &types {
                        primary_source::req::offer(out, source, kind)?;
                    }
                    primary_device::req::set_selection(out, device, Some(source), serial)
                }
            })?;
            self.clipboards.own[at] = Some(source);
        } else if old.is_some() {
            self.send(|out| match board {
                Board::Clipboard => wl_data_device::req::set_selection(out, device, None, serial),
                Board::Primary => primary_device::req::set_selection(out, device, None, serial),
            })?;
        }
        match old {
            Some(old) => self.destroy_source(board, old),
            None => Ok(()),
        }
    }

    /// What the host's selections have said since the last call.
    pub fn take_clipboard(&mut self, into: &mut Vec<FromHost>) {
        into.append(&mut self.clipboards.heard);
    }
}
