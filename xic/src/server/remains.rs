//! What closed windows last showed, kept while they fade out: their surfaces'
//! last buffers, held so that no client gets them back or frees them, and
//! the elements that drew them. Kept only while windows animate; let go when
//! whatever arranges windows says so, or when the window maps again. What
//! covered a locked screen is kept in the same way.

use layout::{Point, Rect};

use super::paint::{surface_elements, window_elements};
use super::popups::Going;
use super::{Client, ClientId, Cx, Fault, Resources, Server, Slots, WindowRef, Wish};
use crate::backend::mapping::Mapping;
use crate::render::scene::{Content, Element, SurfaceKey, shift};
use crate::shell::{Kind, XdgId};
use crate::surface::shm::{Buffer, Shm};
use crate::surface::{BufferId, Effect, SurfaceId};

/// Whose picture is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Of {
    Window(WindowRef),
    /// What a locker showed on a monitor, by registry name.
    Cover(ClientId, u32),
}

impl Of {
    fn client(self) -> ClientId {
        match self {
            Of::Window(window) => window.client,
            Of::Cover(client, _) => client,
        }
    }
}

#[derive(Debug)]
struct Remain {
    of: Of,
    /// Each surface's last buffer, held for as long as this is kept.
    held: Vec<(SurfaceKey, BufferId)>,
    /// Where the surfaces were, about the window's corner, or the monitor's.
    elements: Vec<Element>,
    /// What was asked of how it is shown, which goes on as it fades: its
    /// toplevel is gone by then.
    shown: Shownness,
    /// It is a popup, which the server itself lets go of.
    going: Option<Going>,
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
    /// Keeps what an `xdg_surface` of a client shows now, over its `blur`, if
    /// windows are kept and it shows anything.
    pub(super) fn keep(
        &mut self,
        resources: &mut Resources,
        window: WindowRef,
        blur: bool,
        going: Option<Going>,
    ) {
        let WindowRef { client, xdg } = window;
        let shown = Shownness::of(resources, xdg);
        self.hold(resources, Of::Window(window), (shown, going), |r, out| {
            window_elements(r, client, xdg, blur, out);
        });
    }

    /// Keeps what a locker's `surface` shows, over its `blur`, on the monitor
    /// of that registry name.
    pub(super) fn keep_cover(
        &mut self,
        resources: &mut Resources,
        (client, output): (ClientId, u32),
        surface: SurfaceId,
        blur: bool,
    ) {
        let of = Of::Cover(client, output);
        self.hold(resources, of, (Shownness::default(), None), |r, out| {
            surface_elements(r, (client, surface), (0, 0), blur, out);
        });
    }

    /// Keeps what `draw` appends, and the buffers it shows.
    fn hold(
        &mut self,
        resources: &mut Resources,
        of: Of,
        (shown, going): (Shownness, Option<Going>),
        draw: impl FnOnce(&Resources, &mut Vec<Element>),
    ) {
        if !self.keep || self.list.iter().any(|r| r.of == of) {
            return;
        }
        let mut elements = Vec::new();
        draw(resources, &mut elements);
        let mut held = Vec::new();
        for element in &elements {
            let Content::Surface(drawn) = element.content else {
                continue;
            };
            let surface = resources.surfaces.get(drawn.key.surface);
            if let Some(attached) = surface.and_then(|s| s.current.buffer) {
                resources.shm.hold(attached.buffer);
                held.push((drawn.key, attached.buffer));
            }
        }
        if !elements.is_empty() {
            self.list.push(Remain {
                of,
                held,
                elements,
                shown,
                going,
            });
        }
    }

    /// How a window that is kept is to be shown.
    pub(super) fn shown_as(&self, window: WindowRef) -> Option<Shownness> {
        let found = self.list.iter().find(|r| r.of == Of::Window(window));
        found.map(|r| r.shown)
    }

    /// The popups on their way out, each with what draws it.
    pub(super) fn going(&self) -> impl Iterator<Item = (WindowRef, &Going, &[Element])> {
        self.list.iter().filter_map(|r| match r.of {
            Of::Window(window) => Some((window, r.going.as_ref()?, &r.elements[..])),
            Of::Cover(..) => None,
        })
    }

    /// What is kept that a surface showed.
    fn of_surface(&self, key: SurfaceKey) -> Option<Of> {
        let holds = |r: &&Remain| r.held.iter().any(|(k, _)| *k == key);
        self.list.iter().find(holds).map(|r| r.of)
    }

    /// Whether anything of this client's is kept.
    fn keeps_of(&self, client: ClientId) -> bool {
        self.list.iter().any(|r| r.of.client() == client)
    }

    /// A client left: its windows are gone, what they showed over their `blur`
    /// is kept with the memory behind it. Of its popups nothing is.
    pub(super) fn client_gone(
        &mut self,
        id: ClientId,
        client: &mut Client,
        blur: bool,
        wishes: &mut Vec<Wish>,
    ) {
        self.list
            .retain(|r| r.going.is_none() || r.of.client() != id);
        let shell = &client.resources.shell;
        let toplevel = |x: &crate::shell::XSurface| x.mapped && matches!(x.kind, Kind::Toplevel(_));
        let windows: Vec<XdgId> = shell
            .iter()
            .filter(|(_, x)| toplevel(x))
            .map(|(xdg, _)| xdg)
            .collect();
        for xdg in windows {
            let window = WindowRef { client: id, xdg };
            self.keep(&mut client.resources, window, blur, None);
            wishes.push(Wish::Unmapped(window));
        }
        if self.keeps_of(id) {
            self.orphans
                .push((id, std::mem::take(&mut client.resources.shm)));
        }
    }

    /// Lets go of what is kept: the buffers it holds that are a leaving
    /// client's are freed here, the others are handed back for dropping.
    fn take(&mut self, of: Of) -> Option<Vec<BufferId>> {
        let at = self.list.iter().position(|r| r.of == of)?;
        let remain = self.list.swap_remove(at);
        let buffers = remain.held.into_iter().map(|(_, buffer)| buffer);
        let Some(index) = self.orphans.iter().position(|o| o.0 == of.client()) else {
            return Some(buffers.collect());
        };
        for buffer in buffers {
            self.orphans[index].1.release(buffer);
        }
        if !self.keeps_of(of.client()) {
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
        self.keep(xdg, None);
    }

    pub(super) fn keep(&mut self, xdg: XdgId, going: Option<Going>) {
        let window = WindowRef {
            client: self.client,
            xdg,
        };
        let (blur, remains) = (self.shared.effects.blur(), &mut self.shared.remains);
        remains.keep(self.resources, window, blur, going);
    }

    /// The window maps again: what was kept of it goes, and of any other that
    /// showed in the same surface.
    pub fn forget_window(&mut self, xdg: XdgId) -> Result<(), Fault> {
        let client = self.client;
        let surface = self.resources.shell.get(xdg).map(|x| x.surface);
        let key = surface.map(|surface| SurfaceKey { client, surface });
        let other = key.and_then(|key| self.shared.remains.of_surface(key));
        for of in [Some(Of::Window(WindowRef { client, xdg })), other] {
            let taken = of.and_then(|of| self.shared.remains.take(of));
            for buffer in taken.unwrap_or_default() {
                self.surface_effect(Effect::Drop(buffer, None))?;
            }
        }
        Ok(())
    }
}

impl Server {
    /// Lets go of what was kept of a closed window.
    pub fn forget(&mut self, window: WindowRef) {
        self.drop_kept(Of::Window(window));
    }

    /// The same of all that covered a screen that is unlocked.
    pub(super) fn forget_covers(&mut self) {
        let covers = |r: &Remain| matches!(r.of, Of::Cover(..)).then_some(r.of);
        while let Some(of) = self.shared.remains.list.iter().find_map(covers) {
            self.drop_kept(of);
        }
    }

    fn drop_kept(&mut self, of: Of) {
        let held = self.shared.remains.take(of).unwrap_or_default();
        self.on_client(of.client(), |cx| {
            held.into_iter()
                .try_for_each(|buffer| cx.surface_effect(Effect::Drop(buffer, None)))
        });
    }

    /// Appends what covered the monitor of registry name `output`, which lies
    /// at `at`.
    pub(super) fn compose_kept_cover(&self, output: u32, at: Point, out: &mut Vec<Element>) {
        let list = self.shared.remains.list.iter();
        let its = list.filter(|r| matches!(r.of, Of::Cover(_, o) if o == output));
        for remain in its {
            let from = out.len();
            out.extend(&remain.elements);
            let (x, y) = (at.x.saturating_neg(), at.y.saturating_neg());
            shift(&mut out[from..], Point { x, y });
        }
    }

    /// Appends what was kept of a closed window, drawn with its corner at
    /// `rect`'s and clipped to it; nothing once it is let go.
    pub fn compose_kept(&self, window: WindowRef, rect: Rect, out: &mut Vec<Element>) {
        let list = &self.shared.remains.list;
        let Some(remain) = list.iter().find(|r| r.of == Of::Window(window)) else {
            return;
        };
        let from = out.len();
        out.extend(&remain.elements);
        let (x, y) = (rect.loc.x.saturating_neg(), rect.loc.y.saturating_neg());
        shift(&mut out[from..], Point { x, y });
        for element in &mut out[from..] {
            element.clip = Some(rect);
        }
    }

    /// What is kept of closed windows.
    pub fn remains(&self) -> &Remains {
        &self.shared.remains
    }
}
