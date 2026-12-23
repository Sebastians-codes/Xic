//! What closed windows last showed, kept while they fade out: their surfaces'
//! last buffers, held so that no client gets them back or frees them, and
//! the elements that drew them. Kept only while windows animate; let go when
//! whatever arranges windows says so, or when the window maps again.

use layout::Rect;

use super::paint::window_elements;
use super::{Client, ClientId, Cx, Fault, Resources, Server, Slots, WindowRef, Wish};
use crate::backend::mapping::Mapping;
use crate::render::scene::{Content, Element, SurfaceKey};
use crate::shell::{Kind, XdgId};
use crate::surface::shm::{Buffer, Shm};
use crate::surface::{BufferId, Effect};

#[derive(Debug)]
struct Remain {
    window: WindowRef,
    /// Each surface's last buffer, held for as long as this is kept.
    held: Vec<(SurfaceKey, BufferId)>,
    /// Where the surfaces were, about the window's corner.
    elements: Vec<Element>,
    /// What was asked of how it is shown, which goes on as it fades: its
    /// toplevel is gone by then.
    shown: Shownness,
}

/// How a toplevel is to be shown, whatever windows are.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Shownness {
    pub opacity: Option<f32>,
    pub hidden_from_shares: bool,
}

#[derive(Debug, Default)]
pub struct Remains {
    /// Windows that close are kept: they fade out.
    pub keep: bool,
    list: Vec<Remain>,
    /// The buffers of clients that left while something of theirs was kept.
    orphans: Vec<(ClientId, Shm<Mapping>)>,
}

impl Remains {
    /// Keeps what an `xdg_surface` of a client shows now, if windows are
    /// kept and it shows anything.
    pub fn keep(&mut self, resources: &mut Resources, client: ClientId, xdg: XdgId) {
        let window = WindowRef { client, xdg };
        if !self.keep || self.list.iter().any(|r| r.window == window) {
            return;
        }
        let mut elements = Vec::new();
        window_elements(resources, client, xdg, &mut elements);
        let mut held = Vec::new();
        for element in &elements {
            let Content::Surface(shown) = element.content else {
                continue;
            };
            let surface = resources.surfaces.get(shown.key.surface);
            if let Some(attached) = surface.and_then(|s| s.current.buffer) {
                resources.shm.hold(attached.buffer);
                held.push((shown.key, attached.buffer));
            }
        }
        if !elements.is_empty() {
            self.list.push(Remain {
                window,
                held,
                elements,
                shown: Shownness::of(resources, xdg),
            });
        }
    }

    /// How a window that is kept is to be shown.
    pub(super) fn shown_as(&self, window: WindowRef) -> Option<Shownness> {
        let found = self.list.iter().find(|r| r.window == window);
        found.map(|r| r.shown)
    }

    /// Whether anything of this client's is kept.
    fn keeps_of(&self, client: ClientId) -> bool {
        self.list.iter().any(|r| r.window.client == client)
    }

    /// A client left: its windows are gone, what they showed is kept with
    /// the memory behind it.
    pub fn client_gone(&mut self, id: ClientId, client: &mut Client, wishes: &mut Vec<Wish>) {
        let shell = &client.resources.shell;
        let toplevel = |x: &crate::shell::XSurface| x.mapped && matches!(x.kind, Kind::Toplevel(_));
        let windows: Vec<XdgId> = shell
            .iter()
            .filter(|(_, x)| toplevel(x))
            .map(|(xdg, _)| xdg)
            .collect();
        for xdg in windows {
            self.keep(&mut client.resources, id, xdg);
            wishes.push(Wish::Unmapped(WindowRef { client: id, xdg }));
        }
        if self.keeps_of(id) {
            self.orphans
                .push((id, std::mem::take(&mut client.resources.shm)));
        }
    }

    /// Lets go of a kept window: the buffers it holds that are a leaving
    /// client's are freed here, the others are handed back for dropping.
    fn take(&mut self, window: WindowRef) -> Option<Vec<BufferId>> {
        let at = self.list.iter().position(|r| r.window == window)?;
        let remain = self.list.swap_remove(at);
        let buffers = remain.held.into_iter().map(|(_, buffer)| buffer);
        let Some(index) = self.orphans.iter().position(|o| o.0 == window.client) else {
            return Some(buffers.collect());
        };
        for buffer in buffers {
            self.orphans[index].1.release(buffer);
        }
        if !self.keeps_of(window.client) {
            self.orphans.swap_remove(index);
        }
        Some(Vec::new())
    }

    /// The kept buffer a surface shows, and the store it is in.
    fn find(&self, key: SurfaceKey) -> Option<(Option<&Shm<Mapping>>, BufferId)> {
        let held = self.list.iter().flat_map(|r| &r.held);
        let (_, buffer) = held.into_iter().find(|(k, _)| *k == key)?;
        let orphan = self.orphans.iter().find(|o| o.0 == key.client);
        Some((orphan.map(|o| &o.1), *buffer))
    }

    /// How many windows are kept.
    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}

/// The buffer a surface shows, and the store it is in: kept for a closed
/// window first, else what it shows now.
pub(super) fn shown_buffer<'a>(
    clients: &'a Slots<Client>,
    remains: &'a Remains,
    key: SurfaceKey,
) -> Option<(&'a Shm<Mapping>, &'a Buffer)> {
    let live = clients.get(key.client).map(|c| &c.resources);
    let (shm, buffer) = match remains.find(key) {
        Some((orphan, buffer)) => (orphan.or(live.map(|r| &r.shm))?, buffer),
        None => {
            let resources = live?;
            let attached = resources.surfaces.get(key.surface)?.current.buffer?;
            (&resources.shm, attached.buffer)
        }
    };
    Some((shm, shm.buffer(buffer)?))
}

/// The id of that buffer, while its client is still there.
pub(super) fn shown_id(
    clients: &Slots<Client>,
    remains: &Remains,
    key: SurfaceKey,
) -> Option<BufferId> {
    let resources = &clients.get(key.client)?.resources;
    match remains.find(key) {
        Some((None, buffer)) => Some(buffer),
        Some((Some(_), _)) => None,
        None => Some(resources.surfaces.get(key.surface)?.current.buffer?.buffer),
    }
}

impl Cx<'_> {
    /// Keeps what a toplevel shows as it closes.
    pub fn keep_window(&mut self, xdg: XdgId) {
        self.shared.remains.keep(self.resources, self.client, xdg);
    }

    /// The window maps again: what was kept of it goes.
    pub fn forget_window(&mut self, xdg: XdgId) -> Result<(), Fault> {
        let window = WindowRef {
            client: self.client,
            xdg,
        };
        let held = self.shared.remains.take(window).unwrap_or_default();
        held.into_iter()
            .try_for_each(|buffer| self.surface_effect(Effect::Drop(buffer, None)))
    }
}

impl Server {
    /// Lets go of what was kept of a closed window.
    pub fn forget(&mut self, window: WindowRef) {
        let held = self.shared.remains.take(window).unwrap_or_default();
        self.on_client(window.client, |cx| {
            held.into_iter()
                .try_for_each(|buffer| cx.surface_effect(Effect::Drop(buffer, None)))
        });
    }

    /// Appends what was kept of a closed window, drawn with its corner at
    /// `rect`'s and clipped to it; nothing once it is let go.
    pub fn compose_kept(&self, window: WindowRef, rect: Rect, out: &mut Vec<Element>) {
        let list = &self.shared.remains.list;
        let Some(remain) = list.iter().find(|r| r.window == window) else {
            return;
        };
        for element in &remain.elements {
            let mut placed = *element;
            placed.rect.loc.x = placed.rect.loc.x.saturating_add(rect.loc.x);
            placed.rect.loc.y = placed.rect.loc.y.saturating_add(rect.loc.y);
            placed.clip = Some(rect);
            out.push(placed);
        }
    }

    /// What is kept of closed windows.
    pub fn remains(&self) -> &Remains {
        &self.shared.remains
    }
}
