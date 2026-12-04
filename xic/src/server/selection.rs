//! The selection (copy and paste) between xic's own clients. The host's
//! clipboard and drag and drop come later.

use std::os::fd::OwnedFd;

use wire::proto::{Iface, wl_data_device, wl_data_offer, wl_data_source};

use super::{ClientId, Cx, Data, Fault, Object, Server};

/// The most types one source may offer.
pub const MOST_TYPES: usize = 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub client: ClientId,
    /// Its `wl_data_source`.
    pub source: u32,
}

/// Something a client asked of the selection that involves another.
#[derive(Debug)]
pub enum Clipboard {
    /// A new selection, or none: tell whoever should know.
    Changed { replaced: Option<Selection> },
    /// Write the selection's contents of this type into the descriptor.
    Paste {
        from: Selection,
        kind: String,
        into: OwnedFd,
    },
}

impl Cx<'_> {
    /// Tells this client's data devices what the selection is.
    pub fn offer_selection(&mut self) -> Result<(), Fault> {
        if self.shared.focus.map(|f| f.client) != Some(self.client) {
            return Ok(());
        }
        self.shared
            .clipboard
            .push(Clipboard::Changed { replaced: None });
        Ok(())
    }

    fn offer(
        &mut self,
        device: u32,
        selection: Option<(Selection, &[String])>,
    ) -> Result<(), Fault> {
        let version = self.objects.get(device).map_or(1, |o| o.version);
        let offer = selection.and_then(|(from, types)| {
            let object = Object {
                iface: Iface::WlDataOffer,
                version,
            };
            Some((self.objects.create(object)?, from, types))
        });
        if let Some((id, from, types)) = offer {
            self.resources.set(id, Data::Offer(from));
            self.send(device, |out| {
                wl_data_device::ev::data_offer(out, device, id)
            })?;
            for kind in types {
                self.send(id, |out| wl_data_offer::ev::offer(out, id, kind))?;
            }
        }
        let id = offer.map(|o| o.0);
        self.send(device, |out| wl_data_device::ev::selection(out, device, id))
    }
}

impl Server {
    /// The types of the selection, if its source still exists.
    fn types(&self, selection: Selection) -> Option<Vec<String>> {
        let client = self.client(selection.client)?;
        match client.resources.data(selection.source) {
            Data::Source(types) => Some(types.clone()),
            _ => None,
        }
    }

    /// Forgets a selection whose source, or whole client, is gone.
    pub(super) fn selection_gone(&mut self, client: ClientId, source: Option<u32>) {
        let gone = self
            .shared
            .selection
            .is_some_and(|s| s.client == client && source.is_none_or(|source| source == s.source));
        if gone {
            self.shared.selection = None;
            self.shared
                .clipboard
                .push(Clipboard::Changed { replaced: None });
        }
    }

    /// Carries out what clients asked of the selection.
    pub fn serve_clipboard(&mut self) {
        while let Some(asked) = self.shared.clipboard.pop() {
            match asked {
                Clipboard::Changed { replaced } => self.announce_selection(replaced),
                Clipboard::Paste { from, kind, into } => {
                    if self.shared.selection != Some(from) {
                        continue;
                    }
                    self.on_client(from.client, |cx| {
                        let source = from.source;
                        cx.send(source, |out| {
                            wl_data_source::ev::send(out, source, &kind, into)
                        })
                    });
                }
            }
        }
    }

    fn announce_selection(&mut self, replaced: Option<Selection>) {
        if let Some(old) = replaced {
            self.on_client(old.client, |cx| match cx.resources.data(old.source) {
                Data::Source(_) => {
                    let source = old.source;
                    cx.send(source, |out| wl_data_source::ev::cancelled(out, source))
                }
                _ => Ok(()),
            });
        }
        let Some(focus) = self.shared.focus else {
            return;
        };
        let selection = self.shared.selection;
        let found = selection.and_then(|s| Some((s, self.types(s)?)));
        self.on_client(focus.client, |cx| {
            let offered = found.as_ref().map(|(s, types)| (*s, types.as_slice()));
            cx.each(
                |d| matches!(d, Data::DataDevice),
                |cx, device, _| cx.offer(device, offered),
            )
        });
    }
}
