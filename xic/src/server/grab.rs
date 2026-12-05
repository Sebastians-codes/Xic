//! The popup grab: which popups the user's input has given the keyboard to,
//! one chain of one client at a time. `seat` puts the keyboard on the topmost
//! of them that is mapped, and gives it back as they go.

use super::{ClientId, Cx, Fault, Server, WindowRef, Wish};
use crate::shell::{Grab, Kind, Parent, XdgId};

/// The chain, each popup the parent of the next. Empty with no grab.
#[derive(Debug, Default)]
pub struct Grabs {
    client: Option<ClientId>,
    chain: Vec<XdgId>,
    /// The bottom popups of chains another client's grab replaced, until
    /// their holders are told.
    ended: Vec<(ClientId, XdgId)>,
}

impl Grabs {
    /// The client holding the grab.
    pub fn holder(&self) -> Option<ClientId> {
        self.client.filter(|_| !self.chain.is_empty())
    }

    /// A client is gone, and its popups with it.
    pub fn gone(&mut self, client: ClientId) {
        if self.client == Some(client) {
            self.chain.clear();
        }
    }
}

/// What a grab is rooted on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Root {
    Window(WindowRef),
    /// The `wl_surface` of a layer surface, and whether it is in sight.
    Layer((ClientId, u32), bool),
}

/// The grab as it stands: its root and the popup that has the keyboard, if
/// one of the chain is mapped yet.
#[derive(Debug, Clone, Copy)]
pub struct Standing {
    pub root: Root,
    pub keyboard: Option<(ClientId, u32)>,
}

impl Cx<'_> {
    /// Whether this names input of the user's that the client may answer
    /// with a grab: sent to it, while the user has not turned elsewhere. It
    /// has the keyboard, or was clicked and since then the keyboard has not
    /// been moved to another nor a key typed into one.
    fn may_grab(&self, serial: u32) -> bool {
        let sent = self.resources.input.holds(serial) || self.resources.visit.holds(serial);
        let clicked = self.shared.seat.clicked == Some(self.client);
        !self.shared.lock.covered() && sent && (self.focused() || clicked)
    }

    fn grab_of(&self, xdg: XdgId) -> Option<(Parent, Grab)> {
        match &self.resources.shell.get(xdg)?.kind {
            Kind::Popup(p) => Some((p.parent, p.grab)),
            _ => None,
        }
    }

    /// `xdg_popup.grab` of a popup not yet mapped. Refused ones are dismissed
    /// at once; `Err` names the one thing that is a protocol error.
    pub fn take_grab(&mut self, xdg: XdgId, serial: u32) -> Result<(), NotGrabbed> {
        let Some((parent, held)) = self.grab_of(xdg) else {
            return Ok(());
        };
        if held == Grab::Held {
            return Ok(());
        }
        // A popup's parent popup must hold a grab, or have held one.
        let below = match parent {
            Parent::Xdg(id) => self.grab_of(id).map(|(_, grab)| (id, grab)),
            Parent::Layer(_) | Parent::Awaited(_) => None,
        };
        let below = match below {
            Some((_, Grab::Never)) => return Err(NotGrabbed::Parent),
            Some((_, Grab::Dismissed)) => return self.dismiss(xdg).map_err(NotGrabbed::Fault),
            Some((id, Grab::Held)) => Some(id),
            None => None,
        };
        if !self.may_grab(serial) {
            return self.dismiss(xdg).map_err(NotGrabbed::Fault);
        }
        self.stack(xdg, below, parent).map_err(NotGrabbed::Fault)
    }

    /// Puts `xdg` on top of `below`, ending what else was grabbed: another
    /// client's chain, another of this one's, or what was above `below`.
    fn stack(&mut self, xdg: XdgId, below: Option<XdgId>, parent: Parent) -> Result<(), Fault> {
        let ours = self.shared.grabs.client == Some(self.client);
        let chain = &self.shared.grabs.chain;
        let keep = below.filter(|_| ours);
        let keep = keep.and_then(|b| chain.iter().position(|&c| c == b));
        let keep = keep.map_or(0, |at| at + 1);
        if ours {
            if let Some(&first) = chain.get(keep) {
                self.shared.grabs.chain.truncate(keep);
                self.dismiss(first)?;
            }
        } else {
            // Its holder is told when the seat is next settled.
            let old = self.shared.grabs.client.zip(chain.first().copied());
            self.shared.grabs.ended.extend(old);
            self.shared.grabs.chain.clear();
        }
        self.shared.grabs.client = Some(self.client);
        self.shared.grabs.chain.push(xdg);
        if let Some(Kind::Popup(p)) = self.resources.shell.get_mut(xdg).map(|x| &mut x.kind) {
            p.grab = Grab::Held;
        }
        // A click can be on a window that does not have the keyboard: the
        // menu it opens brings it there.
        if let Parent::Xdg(id) = parent {
            let window = WindowRef {
                client: self.client,
                xdg: id,
            };
            let toplevel = self.resources.shell.get(id);
            let toplevel = toplevel.is_some_and(|x| matches!(x.kind, Kind::Toplevel(_)));
            if toplevel && self.shared.focus != Some(window) {
                self.shared.wishes.push(Wish::Activate(window));
            }
        }
        Ok(())
    }
}

/// Why a grab was not taken.
#[derive(Debug)]
pub enum NotGrabbed {
    /// Its parent is a popup without a grab.
    Parent,
    Fault(Fault),
}

impl Server {
    /// Whether some client holds a popup grab.
    pub fn grabbed(&self) -> bool {
        self.shared.grabs.holder().is_some()
    }

    /// Dismisses the whole chain, topmost first.
    pub(super) fn end_grab(&mut self) {
        let grabs = &mut self.shared.grabs;
        let first = grabs.client.zip(grabs.chain.first().copied());
        grabs.chain.clear();
        if let Some((client, popup)) = first {
            self.on_client(client, |cx| cx.dismiss(popup));
        }
    }

    /// Forgets the popups that went, and says what is left.
    pub(super) fn standing_grab(&mut self) -> Option<Standing> {
        while let Some((client, popup)) = self.shared.grabs.ended.pop() {
            self.on_client(client, |cx| cx.dismiss(popup));
        }
        self.prune_grab();
        let client = self.shared.grabs.holder()?;
        let shell = &self.clients.get(client)?.resources.shell;
        let first = *self.shared.grabs.chain.first()?;
        let Kind::Popup(popup) = &shell.get(first)?.kind else {
            return None;
        };
        let root = match popup.parent {
            Parent::Xdg(xdg) => Root::Window(WindowRef { client, xdg }),
            Parent::Layer(object) => {
                let (surface, seen) = self.layer_root(client, object)?;
                Root::Layer((client, surface), seen)
            }
            // Its layer surface has yet to be named.
            Parent::Awaited(_) => return None,
        };
        let mut chain = self.shared.grabs.chain.iter().rev();
        let top = chain.find_map(|&id| shell.get(id).filter(|x| x.mapped));
        Some(Standing {
            root,
            keyboard: top.map(|x| (client, x.wl_surface)),
        })
    }

    /// Cuts the chain at the first popup that no longer holds its grab; what
    /// was above it goes too.
    fn prune_grab(&mut self) {
        let Some(client) = self.shared.grabs.holder() else {
            return;
        };
        let Some(found) = self.clients.get(client) else {
            self.shared.grabs.chain.clear();
            return;
        };
        let holds = |id: &XdgId| {
            let x = found.resources.shell.get(*id);
            x.is_some_and(|x| matches!(&x.kind, Kind::Popup(p) if p.grab == Grab::Held))
        };
        let chain = &mut self.shared.grabs.chain;
        let Some(cut) = chain.iter().position(|id| !holds(id)) else {
            return;
        };
        let above = chain[cut..].iter().find(|id| holds(id)).copied();
        chain.truncate(cut);
        if let Some(above) = above {
            self.on_client(client, |cx| cx.dismiss(above));
        }
    }
}
