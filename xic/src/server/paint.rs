//! What a client's window shows: its surfaces and popups as scene elements,
//! the surface a point is on, and their pixels for drawing.

use std::os::fd::{AsFd, BorrowedFd};

use layout::{Point, Rect};

use super::{Client, ClientId, Hit, Resources, Server, WindowRef};
use crate::backend::fence::{self, Access};
use crate::config;
use crate::log::Level;
use crate::render::cpu::{Host, Image, Pixels};
use crate::render::scene::{Content, Element, Sampling, Scene, Shown, SurfaceKey};
use crate::shell::{Kind, Parent, XdgId};
use crate::surface::dmabuf::Dmabuf;
use crate::surface::shm::{Layout, Memory, PoolId, XRGB8888};
use crate::surface::{Effect, HISTORY, Surface, SurfaceId};

/// A surface and where its top left corner is.
type Visit<'a> = dyn FnMut(SurfaceId, &Surface, (i32, i32)) + 'a;

/// Its size on the monitor; `None` without content.
fn extent(client: &Client, surface: &Surface) -> Option<(i32, i32)> {
    let attached = surface.current.buffer?;
    client.resources.shm.buffer(attached.buffer)?;
    surface.current.size()
}

/// Whether a surface placed at `origin` takes input at `point`.
fn takes(client: &Client, surface: &Surface, origin: (i32, i32), point: Point) -> bool {
    let (x, y) = (
        point.x.saturating_sub(origin.0),
        point.y.saturating_sub(origin.1),
    );
    let inside =
        extent(client, surface).is_some_and(|(w, h)| (0..w).contains(&x) && (0..h).contains(&y));
    inside && surface.current.input.contains(x, y)
}

/// A surface and its subsurfaces, bottom first. The tree is shallow.
fn tree(client: &Client, id: SurfaceId, origin: (i32, i32), visit: &mut Visit<'_>) {
    let Some(surface) = client.resources.surfaces.get(id) else {
        return;
    };
    if surface.current.buffer.is_none() {
        return;
    }
    for &layer in &surface.stack {
        if layer == id {
            visit(id, surface, origin);
            continue;
        }
        let child = client.resources.surfaces.get(layer);
        if let Some(link) = child.and_then(|c| c.link) {
            let at = (
                origin.0.saturating_add(link.position.0),
                origin.1.saturating_add(link.position.1),
            );
            tree(client, layer, at, visit);
        }
    }
}

/// The tree of an `xdg_surface` whose window geometry starts at `corner`.
fn window(client: &Client, xdg: XdgId, corner: (i32, i32), visit: &mut Visit<'_>) {
    let Some(x) = client.resources.shell.get(xdg).filter(|x| x.mapped) else {
        return;
    };
    let inset = x.geometry.map_or((0, 0), |g| (g.x, g.y));
    let origin = (
        corner.0.saturating_sub(inset.0),
        corner.1.saturating_sub(inset.1),
    );
    tree(client, x.surface, origin, visit);
}

/// The popups on an `xdg_surface`, and theirs, each above what opened it.
fn popups(client: &Client, parent: Parent, corner: (i32, i32), visit: &mut Visit<'_>) {
    for (id, x) in client.resources.shell.iter() {
        let Kind::Popup(popup) = &x.kind else {
            continue;
        };
        if popup.parent == parent && x.mapped {
            let at = (
                corner.0.saturating_add(popup.place.x),
                corner.1.saturating_add(popup.place.y),
            );
            window(client, id, at, visit);
            popups(client, Parent::Xdg(id), at, visit);
        }
    }
}

fn layers(client: &Client, at: WindowRef, rect: Rect, popup: bool, visit: &mut Visit<'_>) {
    let corner = (rect.loc.x, rect.loc.y);
    match popup {
        true => popups(client, Parent::Xdg(at.xdg), corner, visit),
        false => window(client, at.xdg, corner, visit),
    }
}

fn shown(client: ClientId, id: SurfaceId, surface: &Surface) -> Shown {
    let recent = surface.current.recent;
    Shown {
        key: SurfaceKey {
            client,
            surface: id,
        },
        source: surface.current.crop().unwrap_or_default(),
        version: surface.current.version,
        recent: std::array::from_fn::<_, HISTORY, _>(|i| {
            let r = recent[i];
            Rect::new(r.x, r.y, r.width, r.height)
        }),
    }
}

impl Server {
    /// Appends what a window placed at `rect` shows, or the popups on it.
    pub fn compose(&self, at: WindowRef, rect: Rect, popup: bool, out: &mut Vec<Element>) {
        let Some(client) = self.client(at.client) else {
            return;
        };
        if !popup {
            // Behind what the client leaves uncovered or lets through.
            out.push(Element::new(Content::Fill, rect, config::WINDOW_BACKGROUND));
        }
        layers(client, at, rect, popup, &mut |id, surface, origin| {
            let Some((w, h)) = extent(client, surface) else {
                return;
            };
            let shown = shown(at.client, id, surface);
            let place = Rect::new(origin.0, origin.1, w, h);
            let mut element = Element::new(Content::Surface(shown), place, 0);
            element.clip = (!popup).then_some(rect);
            out.push(element);
        });
    }

    /// Appends a surface and its subsurfaces, at `origin`.
    pub(super) fn compose_tree(
        &self,
        id: ClientId,
        client: &Client,
        surface: SurfaceId,
        origin: (i32, i32),
        out: &mut Vec<Element>,
    ) {
        tree(client, surface, origin, &mut |surface, state, origin| {
            let Some((w, h)) = extent(client, state) else {
                return;
            };
            let shown = shown(id, surface, state);
            let place = Rect::new(origin.0, origin.1, w, h);
            out.push(Element::new(Content::Surface(shown), place, 0));
        });
    }

    /// The topmost of a surface at `origin` and its subsurfaces that takes
    /// input at `point`.
    pub(super) fn hit_tree(
        &self,
        id: ClientId,
        client: &Client,
        surface: SurfaceId,
        origin: (i32, i32),
        point: Point,
    ) -> Option<Hit> {
        let mut found = None;
        tree(client, surface, origin, &mut |_, state, origin| {
            if takes(client, state, origin, point) {
                found = Some(Hit {
                    client: id,
                    surface: state.object,
                    origin,
                    popup: false,
                });
            }
        });
        found
    }

    /// Appends the popups on something whose corner is at `corner`.
    pub(super) fn compose_popups(
        &self,
        id: ClientId,
        client: &Client,
        parent: Parent,
        corner: (i32, i32),
        out: &mut Vec<Element>,
    ) {
        popups(client, parent, corner, &mut |surface, state, origin| {
            if let Some((w, h)) = extent(client, state) {
                let shown = shown(id, surface, state);
                let place = Rect::new(origin.0, origin.1, w, h);
                out.push(Element::new(Content::Surface(shown), place, 0));
            }
        });
    }

    /// The topmost popup surface on something that takes input at `point`.
    pub(super) fn hit_popups(
        &self,
        id: ClientId,
        client: &Client,
        parent: Parent,
        corner: (i32, i32),
        point: Point,
    ) -> Option<Hit> {
        let mut found = None;
        popups(client, parent, corner, &mut |_, state, origin| {
            if takes(client, state, origin, point) {
                found = Some(Hit {
                    client: id,
                    surface: state.object,
                    origin,
                    popup: true,
                });
            }
        });
        found
    }

    /// The topmost surface of a window, or of its popups, that takes input
    /// at `point`.
    pub fn hit(&self, at: WindowRef, rect: Rect, popup: bool, point: Point) -> Option<Hit> {
        let client = self.client(at.client)?;
        let mut found = None;
        layers(client, at, rect, popup, &mut |_, surface, origin| {
            if takes(client, surface, origin, point) {
                found = Some(Hit {
                    client: at.client,
                    surface: surface.object,
                    origin,
                    popup,
                });
            }
        });
        found
    }

    /// A frame of `scene` is being drawn and signals `fence` when done: the
    /// dmabufs it shows carry that, so a client writing to one waits.
    pub fn read_by(&self, scene: &Scene, fence: BorrowedFd<'_>) {
        for element in &scene.elements {
            let Content::Surface(shown) = element.content else {
                continue;
            };
            let Some(plane) = self.dmabuf_of(shown.key).and_then(|d| d.planes.first()) else {
                continue;
            };
            if let Err(error) = fence::attach(plane.fd.as_fd(), fence, Access::Read) {
                crate::log!(Level::Debug, "a client's dmabuf takes no fence: {error}");
            }
        }
    }

    /// The GPU is done copying from clients' memory: whatever has been
    /// replaced meanwhile goes back to its client.
    pub fn release_pins(&mut self) {
        while let Some((id, buffer)) = self.pinned.pop() {
            self.on_client(id, |cx| cx.surface_effect(Effect::Drop(buffer, None)));
        }
    }

    /// The dmabuf a surface shows.
    fn dmabuf_of(&self, key: SurfaceKey) -> Option<&Dmabuf> {
        let resources = &self.clients.get(key.client)?.resources;
        let attached = resources.surfaces.get(key.surface)?.current.buffer?;
        match &resources.shm.buffer(attached.buffer)?.memory {
            Memory::Dmabuf(dmabuf) => Some(dmabuf),
            Memory::Pool(_) => None,
        }
    }

    /// Clients' pixels, for drawing a scene.
    pub fn pixels(&mut self) -> ClientPixels<'_> {
        ClientPixels {
            lost: Vec::new(),
            server: self,
        }
    }
}

/// Reads rows straight from clients' pools.
pub struct ClientPixels<'a> {
    server: &'a mut Server,
    /// Clients whose memory was gone while reading.
    lost: Vec<ClientId>,
}

/// Premultiplied `over` on `under`.
fn composite(under: u32, over: u32) -> u32 {
    let rest = 255 - (over >> 24);
    let channel = |shift: u32| {
        let (u, o) = ((under >> shift) & 0xff, (over >> shift) & 0xff);
        (o + (u * rest + 127) / 255).min(255) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// The buffer pixel shown at `at` along one axis, within `pixels`.
fn sample(sampling: &Sampling, axis: usize, at: i32, pixels: i32) -> i32 {
    let pixel = sampling.position(axis, at) >> 16;
    pixel.min(pixels.max(1) as u64 - 1) as i32
}

impl ClientPixels<'_> {
    fn lose(&mut self, client: ClientId) {
        if !self.lost.contains(&client) {
            self.lost.push(client);
        }
    }

    /// `None` when the memory is gone.
    fn composed(
        &mut self,
        shown: &Shown,
        size: (i32, i32),
        from: (i32, i32),
        into: &mut [u32],
    ) -> Option<()> {
        let Server { clients, line, .. } = &mut *self.server;
        let Some(client) = clients.get_mut(shown.key.client) else {
            return Some(());
        };
        let resources = &mut client.resources;
        let surface = resources.surfaces.get(shown.key.surface);
        let attached = surface.and_then(|s| s.current.buffer);
        let buffer = attached.and_then(|a| resources.shm.buffer(a.buffer));
        let found = buffer.and_then(|b| match b.memory {
            Memory::Pool(pool) => Some((b.layout, pool)),
            // The CPU cannot read these.
            Memory::Dmabuf(_) => None,
        });
        let Some((layout, pool)) = found else {
            return Some(());
        };
        let sampling = shown.sampling(size);
        let wanted = into.len().min((size.0 - from.0).max(0) as usize);
        if wanted == 0 {
            return Some(());
        }
        let column = |i: usize| sample(&sampling, 0, from.0 + i as i32, layout.width);
        let (first, last) = (column(0), column(wanted - 1));
        let y = sample(&sampling, 1, from.1, layout.height);
        let row = layout.offset as usize + y as usize * layout.stride as usize;
        let start = row + first as usize * 4;
        let span = (last - first) as usize + 1;
        let mapping = &resources.shm.pool_mut(pool)?.mapping;
        let opaque = layout.format == XRGB8888;
        // One buffer pixel for each of ours: straight into the picture.
        if opaque && sampling.step[0] == 1 << 16 {
            return mapping
                .read_words(start, &mut into[..span.min(wanted)])
                .ok();
        }
        line.resize(span, 0);
        mapping.read_words(start, line).ok()?;
        for (i, pixel) in into.iter_mut().take(wanted).enumerate() {
            let source = line[(column(i) - first) as usize];
            *pixel = match opaque {
                true => source,
                false => composite(*pixel, source),
            };
        }
        Some(())
    }

    /// The shared-memory buffer a surface shows: its layout and pool.
    fn attached(&mut self, key: SurfaceKey) -> Option<(Layout, PoolId, &mut Resources)> {
        let client = self.server.clients.get_mut(key.client)?;
        let resources = &mut client.resources;
        let surface = resources.surfaces.get(key.surface);
        let attached = surface.and_then(|s| s.current.buffer);
        let buffer = attached.and_then(|a| resources.shm.buffer(a.buffer))?;
        match buffer.memory {
            Memory::Pool(pool) => Some((buffer.layout, pool, resources)),
            Memory::Dmabuf(_) => None,
        }
    }

    /// Raw pixels of a buffer row; `None` when the memory is gone.
    fn copy(&mut self, key: SurfaceKey, at: (i32, i32), into: &mut [u32]) -> Option<bool> {
        let Some((layout, pool, resources)) = self.attached(key) else {
            return Some(false);
        };
        let (x, y) = at;
        let width = into.len() as i32;
        if x < 0 || y < 0 || y >= layout.height || x.saturating_add(width) > layout.width {
            return Some(false);
        }
        let start = layout.offset as usize + y as usize * layout.stride as usize + x as usize * 4;
        let mapping = &resources.shm.pool_mut(pool)?.mapping;
        mapping.read_words(start, into).ok()?;
        Some(true)
    }

    /// Ends the clients whose memory turned out to be gone.
    pub fn finish(self) {
        let ClientPixels { server, lost } = self;
        for id in lost {
            server.memory_gone(id);
        }
    }
}

impl Pixels for ClientPixels<'_> {
    fn row(&mut self, shown: &Shown, size: (i32, i32), from: (i32, i32), into: &mut [u32]) {
        if self.composed(shown, size, from, into).is_none() {
            self.lose(shown.key.client);
        }
    }

    fn image(&mut self, key: SurfaceKey) -> Option<Image> {
        if let Some(dmabuf) = self.server.dmabuf_of(key) {
            return Some(Image {
                width: dmabuf.width,
                height: dmabuf.height,
                opaque: dmabuf.opaque(),
                import: Some(dmabuf.serial),
            });
        }
        let (layout, ..) = self.attached(key)?;
        Some(Image {
            width: layout.width,
            height: layout.height,
            opaque: layout.format == XRGB8888,
            import: None,
        })
    }

    fn host(&self, key: SurfaceKey) -> Option<Host<'_>> {
        let resources = &self.server.clients.get(key.client)?.resources;
        let attached = resources.surfaces.get(key.surface)?.current.buffer?;
        let buffer = resources.shm.buffer(attached.buffer)?;
        let Memory::Pool(pool) = buffer.memory else {
            return None;
        };
        let mapping = &resources.shm.pool(pool)?.mapping;
        let layout = buffer.layout;
        let (offset, stride) = (layout.offset as usize, layout.stride as usize);
        // The GPU copies whole words.
        let words = offset.is_multiple_of(4) && stride.is_multiple_of(4);
        (words && mapping.is_sealed() && mapping.is_whole()).then(|| Host {
            pool: mapping.serial(),
            file: mapping.file(),
            length: mapping.length(),
            offset,
            stride,
        })
    }

    fn pin(&mut self, key: SurfaceKey) {
        let Some(client) = self.server.clients.get_mut(key.client) else {
            return;
        };
        let surface = client.resources.surfaces.get(key.surface);
        if let Some(attached) = surface.and_then(|s| s.current.buffer) {
            client.resources.shm.hold(attached.buffer);
            self.server.pinned.push((key.client, attached.buffer));
        }
    }

    fn unpin(&mut self) {
        self.server.release_pins();
    }

    fn dmabuf(&self, key: SurfaceKey) -> Option<&Dmabuf> {
        self.server.dmabuf_of(key)
    }

    fn read(&mut self, key: SurfaceKey, at: (i32, i32), into: &mut [u32]) -> bool {
        match self.copy(key, at, into) {
            Some(copied) => copied,
            None => {
                self.lose(key.client);
                false
            }
        }
    }
}
