//! The two selections, the clipboard and the primary (middle click) one:
//! between xic's clients, and shared with the host. Contents are never kept;
//! the one who asks hands a descriptor to the one who has them.

mod control;

use std::os::fd::OwnedFd;

use wire::conn::FDS_PER_SEND;
use wire::proto::ext_data_control_source_v1 as control_source;
use wire::proto::zwp_primary_selection_device_v1 as primary_device;
use wire::proto::zwp_primary_selection_offer_v1 as primary_offer;
use wire::proto::zwp_primary_selection_source_v1 as primary_source;
use wire::proto::{Iface, wl_data_device, wl_data_offer, wl_data_source};

use super::{ClientId, Cx, Data, DragIcon, Fault, Object, Server};
use crate::log::Level;

/// The most types one source may offer.
pub const MOST_TYPES: usize = 64;
/// The most orders kept for a host that isn't there to take them.
const MOST_ORDERS: usize = 64;
/// How many unsent bytes a source may have before no more pastes are asked of
/// it.
const PASTES_BEHIND: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    Clipboard,
    Primary,
}

impl Board {
    fn index(self) -> usize {
        self as usize
    }
}

/// A client's source.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub client: ClientId,
    /// Its `wl_data_source` or primary source.
    pub source: u32,
}

/// Who has what was copied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Owner {
    Client(Selection),
    /// Something on the host, offering these types.
    Host(Vec<String>),
}

/// Where an offer's contents come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Client(Selection),
    Host,
    /// A drag over, or dropped on, the one offered.
    Drag(Selection),
    /// A drag of the host's, by its number.
    HostDrag(u32),
    /// A drag that has moved on.
    Gone,
}

/// What a selection offers, and whence.
type Offered = (Origin, Vec<String>);

/// Something asked of a selection that involves someone else.
#[derive(Debug)]
pub enum Clipboard {
    /// A new owner, or none: tell whoever should know.
    Changed {
        board: Board,
        replaced: Option<Selection>,
    },
    /// Who has the keyboard now is to be told of what is there.
    Show(Board),
    /// A clipboard tool is new.
    Greet,
    /// Write the contents of this type into the descriptor.
    Paste {
        board: Board,
        from: Origin,
        kind: String,
        into: OwnedFd,
    },
}

/// What the host is to be told or asked.
#[derive(Debug)]
pub enum HostOrder {
    /// A client of ours owns this selection now, or nobody does.
    Own {
        board: Board,
        types: Option<Vec<String>>,
    },
    /// Have the host's owner write into the descriptor.
    Receive {
        board: Board,
        kind: String,
        into: OwnedFd,
    },
    /// Of the host's drag over our window: the type a client would take.
    DragAccept(Option<String>),
    /// What a client over which it is can do, and would rather.
    DragActions { actions: u32, preferred: u32 },
    /// Have it written into the descriptor.
    DragReceive { kind: String, into: OwnedFd },
    /// It was dropped and the client is done with it.
    DragFinish,
    /// It came to nothing here.
    DragAbandon,
    /// A drag of a client's is the host's from now on.
    DragStart {
        types: Vec<String>,
        actions: u32,
        icon: Option<DragIcon>,
    },
    /// And that one is over.
    DragEnd,
}

#[derive(Debug, Default)]
pub struct Boards {
    owners: [Option<Owner>; 2],
    /// Whether what they have is not to be kept, for the program it is from.
    secret: [bool; 2],
    /// The clipboard is empty since its program is gone: nobody emptied it.
    left: bool,
    /// What was asked, until served.
    pub asked: Vec<Clipboard>,
    pub to_host: Vec<HostOrder>,
}

impl Boards {
    pub fn owner(&self, board: Board) -> Option<&Owner> {
        self.owners[board.index()].as_ref()
    }

    fn set(&mut self, board: Board, owner: Option<Owner>) -> Option<Selection> {
        let before = std::mem::replace(&mut self.owners[board.index()], owner);
        let replaced = match before {
            Some(Owner::Client(s)) => Some(s),
            _ => None,
        };
        replaced.filter(|&old| self.owner(board) != Some(&Owner::Client(old)))
    }

    pub(super) fn tell_host(&mut self, order: HostOrder) {
        if self.to_host.len() < MOST_ORDERS {
            self.to_host.push(order);
        }
    }

    /// A client takes the selection, or gives it up.
    pub fn take(&mut self, board: Board, source: Option<Selection>, types: Option<Vec<String>>) {
        let replaced = self.set(board, source.map(Owner::Client));
        self.left &= board != Board::Clipboard;
        self.asked.push(Clipboard::Changed { board, replaced });
        self.tell_host(HostOrder::Own { board, types });
    }

    /// Whether this source is the one that owns the selection.
    pub fn owns(&self, board: Board, client: ClientId, source: u32) -> bool {
        self.owner(board) == Some(&Owner::Client(Selection { client, source }))
    }
}

/// The events of one selection's device and offer.
fn send_offer(
    cx: &mut Cx<'_>,
    board: Board,
    device: u32,
    offered: Option<(Origin, &[String])>,
) -> Result<(), Fault> {
    let version = cx.objects.get(device).map_or(1, |o| o.version);
    let iface = match board {
        Board::Clipboard => Iface::WlDataOffer,
        Board::Primary => Iface::ZwpPrimarySelectionOfferV1,
    };
    // A client sitting on too many old offers is offered nothing more.
    let offer = offered.and_then(|(from, types)| {
        Some((cx.objects.create(Object { iface, version })?, from, types))
    });
    if let Some((id, from, types)) = offer {
        cx.resources.set(id, Data::Offer(board, from));
        cx.send(device, |out| match board {
            Board::Clipboard => wl_data_device::ev::data_offer(out, device, id),
            Board::Primary => primary_device::ev::data_offer(out, device, id),
        })?;
        for kind in types {
            cx.send(id, |out| match board {
                Board::Clipboard => wl_data_offer::ev::offer(out, id, kind),
                Board::Primary => primary_offer::ev::offer(out, id, kind),
            })?;
        }
    }
    let id = offer.map(|o| o.0);
    cx.send(device, |out| match board {
        Board::Clipboard => wl_data_device::ev::selection(out, device, id),
        Board::Primary => primary_device::ev::selection(out, device, id),
    })
}

impl Cx<'_> {
    /// Tells this client, if it has the keyboard, what the selections are.
    /// Not while the screen is locked: what was copied, a password for one,
    /// is nothing to paste at the lock screen.
    pub fn offer_selections(&mut self) -> Result<(), Fault> {
        if self.focused() && !self.shared.lock.covered() {
            for board in [Board::Clipboard, Board::Primary] {
                self.shared.boards.asked.push(Clipboard::Show(board));
            }
        }
        Ok(())
    }

    /// Takes the selection for one of this client's sources, if it may; see
    /// [`Cx::may_take_selection`]. A refused source is told it holds nothing.
    pub fn select(&mut self, board: Board, source: Option<u32>, serial: u32) -> Result<(), Fault> {
        if !self.may_take_selection(serial) {
            return match source {
                Some(source) => self.cancel(board, source),
                None => Ok(()),
            };
        }
        let types = source.and_then(|s| match self.resources.data(s) {
            Data::Source(of, types) if *of == board => Some(types.clone()),
            _ => None,
        });
        let selection = source.map(|source| Selection {
            client: self.client,
            source,
        });
        self.shared.boards.take(board, selection, types);
        Ok(())
    }

    pub fn cancel(&mut self, board: Board, source: u32) -> Result<(), Fault> {
        let tool = matches!(self.resources.data(source), Data::ControlSource(..));
        self.send(source, |out| match board {
            _ if tool => control_source::ev::cancelled(out, source),
            Board::Clipboard => wl_data_source::ev::cancelled(out, source),
            Board::Primary => primary_source::ev::cancelled(out, source),
        })
    }

    /// Passes another client's wish to paste on to the source. Not while the
    /// source is far behind with what it was sent: another could else pile up
    /// wishes until it is taken for dead. The one pasting reads nothing.
    pub(super) fn paste_into(
        &mut self,
        board: Board,
        source: u32,
        kind: &str,
        into: OwnedFd,
    ) -> Result<(), Fault> {
        if self.far_behind() {
            // What the socket takes now is no reason to refuse.
            if let Err(error) = self.outgoing.flush() {
                crate::log!(Level::Debug, "a source cannot be written to: {error}");
            }
        }
        if self.far_behind() {
            crate::log!(Level::Debug, "a paste is dropped: its source is behind");
            return Ok(());
        }
        self.write_into(board, source, kind, into)
    }

    fn far_behind(&self) -> bool {
        self.outgoing.queued_fds() >= FDS_PER_SEND || self.outgoing.pending() >= PASTES_BEHIND
    }

    pub(super) fn write_into(
        &mut self,
        board: Board,
        source: u32,
        kind: &str,
        into: OwnedFd,
    ) -> Result<(), Fault> {
        let tool = matches!(self.resources.data(source), Data::ControlSource(..));
        self.send(source, |out| match board {
            _ if tool => control_source::ev::send(out, source, kind, into),
            Board::Clipboard => wl_data_source::ev::send(out, source, kind, into),
            Board::Primary => primary_source::ev::send(out, source, kind, into),
        })
    }
}

impl Server {
    /// The types the selection offers, if its owner still has it.
    fn offered(&self, board: Board) -> Option<Offered> {
        match self.shared.boards.owner(board)? {
            Owner::Host(types) => Some((Origin::Host, types.clone())),
            Owner::Client(s) => match self.client(s.client)?.resources.data(s.source) {
                Data::Source(_, types) | Data::ControlSource(_, types) => {
                    Some((Origin::Client(*s), types.clone()))
                }
                _ => None,
            },
        }
    }

    /// Forgets the selections whose source, or whole client, is gone.
    pub(super) fn selection_gone(&mut self, client: ClientId, source: Option<u32>) {
        for board in [Board::Clipboard, Board::Primary] {
            let gone = matches!(self.shared.boards.owner(board), Some(Owner::Client(s))
                if s.client == client && source.is_none_or(|source| source == s.source));
            if gone {
                self.shared.boards.take(board, None, None);
                self.shared.boards.left |= board == Board::Clipboard;
            }
        }
    }

    /// The host's selection changed to something of these types, or nothing.
    pub fn host_selection(&mut self, board: Board, types: Option<Vec<String>>) {
        let ours = matches!(self.shared.boards.owner(board), Some(Owner::Client(_)));
        // Nothing on the host doesn't take away what a client of ours has.
        if types.is_none() && ours {
            return;
        }
        let types = types.map(|mut t| {
            t.truncate(MOST_TYPES);
            Owner::Host(t)
        });
        let replaced = self.shared.boards.set(board, types);
        let asked = Clipboard::Changed { board, replaced };
        self.shared.boards.asked.push(asked);
    }

    /// The host wants what a client of ours copied.
    pub fn host_wants(&mut self, board: Board, kind: &str, into: OwnedFd) {
        if let Some(&Owner::Client(s)) = self.shared.boards.owner(board) {
            self.on_client(s.client, |cx| cx.write_into(board, s.source, kind, into));
        }
    }

    /// Carries out what was asked of the selections.
    pub fn serve_clipboard(&mut self) {
        while let Some((client, source)) = self.shared.gone_sources.pop() {
            self.drag_gone(client, Some(source));
        }
        self.serve_drag();
        while let Some(asked) = self.shared.boards.asked.pop() {
            match asked {
                Clipboard::Changed { board, replaced } => {
                    self.shared.boards.secret[board.index()] = self.is_excepted(board);
                    self.announce(board, replaced);
                    if std::mem::take(&mut self.shared.boards.left) {
                        self.each_keeper(|cx, object| cx.tell_copy_left(object));
                    }
                    self.tell_tools(board);
                }
                Clipboard::Show(board) => {
                    self.show(board);
                    // Those who missed one while the screen was locked.
                    self.greet_tools();
                }
                Clipboard::Greet => self.greet_tools(),
                Clipboard::Paste {
                    board,
                    from,
                    kind,
                    into,
                } => self.paste(board, from, kind, into),
            }
        }
    }

    /// A stale offer, whose owner has changed since, gets nothing.
    fn paste(&mut self, board: Board, from: Origin, kind: String, into: OwnedFd) {
        match (from, self.shared.boards.owner(board)) {
            (Origin::Host, Some(Owner::Host(_))) => {
                let order = HostOrder::Receive { board, kind, into };
                self.shared.boards.tell_host(order);
            }
            (Origin::Client(s), Some(&Owner::Client(now))) if s == now => {
                self.on_client(s.client, |cx| cx.paste_into(board, s.source, &kind, into));
            }
            (Origin::HostDrag(drag), _) if drag == self.shared.dnd.host_drags() => {
                let order = HostOrder::DragReceive { kind, into };
                self.shared.boards.tell_host(order);
            }
            (Origin::Drag(s), _) => {
                self.on_client(s.client, |cx| match cx.resources.data(s.source) {
                    Data::Source(..) => cx.paste_into(board, s.source, &kind, into),
                    _ => Ok(()),
                });
            }
            _ => {}
        }
    }

    fn announce(&mut self, board: Board, replaced: Option<Selection>) {
        if let Some(old) = replaced {
            self.on_client(old.client, |cx| match cx.resources.data(old.source) {
                Data::Source(of, _) | Data::ControlSource(Some(of), _) if *of == board => {
                    cx.cancel(board, old.source)
                }
                _ => Ok(()),
            });
        }
        self.show(board);
    }

    /// Tells who has the keyboard.
    fn show(&mut self, board: Board) {
        // The lock screen hears of none; see `offer_selections`.
        let Some(client) = self.typing().filter(|_| !self.locked()) else {
            return;
        };
        let found = self.offered(board);
        self.on_client(client, |cx| {
            let offered = found.as_ref().map(|(from, t)| (*from, t.as_slice()));
            cx.each(
                |d| matches!(d, Data::Device(_)),
                |cx, device, _| match cx.resources.data(device) {
                    Data::Device(of) if *of == board => send_offer(cx, board, device, offered),
                    _ => Ok(()),
                },
            )
        });
    }
}
