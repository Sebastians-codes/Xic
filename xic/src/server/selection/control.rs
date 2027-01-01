//! The selections as clipboard tools see them (`ext-data-control-v1`): told
//! of every one and free to set one, with no window and no keyboard. Only for
//! programs on a socket xic trusts, as what is copied may be a password.

use wire::proto::Iface;
use wire::proto::ext_data_control_device_v1::{error, ev as device_ev};
use wire::proto::ext_data_control_offer_v1::ev as offer_ev;
use wire::proto::xic_copies_v1;

use super::{Board, Cx, Data, Fault, Object, Offered, Owner, Selection, Server};
use crate::config::SECRET_KIND;
use crate::copying::Settings;

const BOTH: [Board; 2] = [Board::Clipboard, Board::Primary];

/// Tells a tool's `device` what the selection is.
fn tell(
    cx: &mut Cx<'_>,
    board: Board,
    device: u32,
    offered: Option<&Offered>,
) -> Result<(), Fault> {
    let object = Object {
        iface: Iface::ExtDataControlOfferV1,
        version: 1,
    };
    // One sitting on too many old offers is offered nothing more.
    let new = offered.and_then(|offered| Some((cx.objects.create(object)?, offered)));
    if let Some((id, (from, types))) = new {
        cx.resources.set(id, Data::Offer(board, *from));
        cx.send(device, |out| device_ev::data_offer(out, device, id))?;
        for kind in types {
            cx.send(id, |out| offer_ev::offer(out, id, kind))?;
        }
    }
    let id = new.map(|n| n.0);
    cx.send(device, |out| match board {
        Board::Clipboard => device_ev::selection(out, device, id),
        Board::Primary => device_ev::primary_selection(out, device, id),
    })
}

impl Cx<'_> {
    /// Tells what keeps the copies how much it may.
    pub fn tell_copy_rules(&mut self, object: u32) -> Result<(), Fault> {
        let rules = self.shared.copying.rules();
        self.send(object, |out| {
            xic_copies_v1::ev::rules(out, object, rules.most, rules.seconds)
        })
    }

    /// Tells it that what is on the clipboard went with its program.
    pub(super) fn tell_copy_left(&mut self, object: u32) -> Result<(), Fault> {
        self.send(object, |out| xic_copies_v1::ev::left(out, object))
    }

    /// Takes the selection for a tool's source, or empties it. A source is
    /// good for one time.
    pub fn control_select(
        &mut self,
        device: u32,
        board: Board,
        source: Option<u32>,
    ) -> Result<(), Fault> {
        let Some(source) = source else {
            self.shared.boards.take(board, None, None);
            return Ok(());
        };
        let types = match self.resources.data_mut(source) {
            Some(Data::ControlSource(used @ None, types)) => {
                *used = Some(board);
                types.clone()
            }
            Some(Data::ControlSource(..)) => {
                let code = error::USED_SOURCE;
                return Err(Fault::protocol(device, code, "the source was used"));
            }
            _ => return Err(Fault::invalid_object(device, "not a source")),
        };
        let selection = Selection {
            client: self.client,
            source,
        };
        self.shared.boards.take(board, Some(selection), Some(types));
        Ok(())
    }
}

impl Server {
    /// What is to be kept of what is copied from now on, as the user set it.
    pub fn follow_copying(&mut self, set: &Settings) {
        if self.shared.copying == *set {
            return;
        }
        let before = std::mem::replace(&mut self.shared.copying, set.clone());
        if before.rules() != set.rules() {
            self.each_keeper(|cx, object| cx.tell_copy_rules(object));
        }
    }

    /// Has whatever keeps the copies hear of something.
    pub(super) fn each_keeper(
        &mut self,
        mut act: impl FnMut(&mut Cx<'_>, u32) -> Result<(), Fault>,
    ) {
        let tools = self.clients().filter(|(_, c)| c.controls());
        for client in tools.map(|(id, _)| id).collect::<Vec<_>>() {
            self.on_client(client, |cx| {
                let keeper = |d: &Data| matches!(d, Data::CopyRules);
                cx.each(keeper, |cx, object, _| act(cx, object))
            });
        }
    }

    /// Whether the user wants nothing kept of the program this is from.
    pub(super) fn is_excepted(&self, board: Board) -> bool {
        let set = &self.shared.copying;
        let Some(&Owner::Client(Selection { client, .. })) = self.shared.boards.owner(board) else {
            return false;
        };
        // That one stands for all X11 programs: it is the one in use.
        if self.shared.proxy == Some(client) {
            let used = self.shared.focus.filter(|f| f.client == client);
            return used.is_some_and(|f| self.app_id(f).is_some_and(|app| set.excepts(app)));
        }
        let shell = self.client(client).map(|c| &c.resources.shell);
        shell.is_some_and(|shell| shell.app_ids().any(|app| set.excepts(app)))
    }

    /// As `offered`, and marked as a secret if it is not to be kept.
    fn offered_to_tools(&self, board: Board) -> Option<Offered> {
        let (from, mut types) = self.offered(board)?;
        if self.shared.boards.secret[board.index()] && !types.iter().any(|t| t == SECRET_KIND) {
            types.push(SECRET_KIND.to_owned());
        }
        Some((from, types))
    }

    /// Has every device of the tools that is `told`, or not, hear of it.
    fn each_tool(
        &mut self,
        told: bool,
        mut act: impl FnMut(&mut Cx<'_>, u32) -> Result<(), Fault>,
    ) {
        let tools = self.clients().filter(|(_, c)| c.controls());
        let tools: Vec<_> = tools.map(|(id, _)| id).collect();
        for client in tools {
            self.on_client(client, |cx| {
                cx.each(
                    |d| matches!(d, Data::ControlDevice(_)),
                    |cx, device, _| match cx.resources.data(device) {
                        Data::ControlDevice(is) if *is == told => act(cx, device),
                        _ => Ok(()),
                    },
                )
            });
        }
    }

    /// Tells the tools of a new selection. While the screen is locked they
    /// hear of none, and are new again once it is not.
    pub(super) fn tell_tools(&mut self, board: Board) {
        if self.locked() {
            self.each_tool(true, |cx, device| {
                cx.resources.set(device, Data::ControlDevice(false));
                Ok(())
            });
            return;
        }
        let offered = self.offered_to_tools(board);
        self.each_tool(true, |cx, device| tell(cx, board, device, offered.as_ref()));
    }

    /// Tells the tools' new devices of both selections.
    pub(super) fn greet_tools(&mut self) {
        if self.locked() {
            return;
        }
        let both = BOTH.map(|board| (board, self.offered_to_tools(board)));
        self.each_tool(false, |cx, device| {
            for (board, offered) in &both {
                tell(cx, *board, device, offered.as_ref())?;
            }
            cx.resources.set(device, Data::ControlDevice(true));
            Ok(())
        });
    }
}
