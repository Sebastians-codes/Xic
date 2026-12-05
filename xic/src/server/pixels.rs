//! Clients' pixels, for whatever draws a scene of them, and their dmabufs
//! while a frame reads them.

use std::os::fd::{AsFd, BorrowedFd};

use super::{ClientId, Resources, Server};
use crate::backend::fence::{self, Access};
use crate::log::Level;
use crate::render::cpu::{Host, Image, Pixels};
use crate::render::scene::{Content, Sampling, Scene, Shown, SurfaceKey};
use crate::surface::Effect;
use crate::surface::dmabuf::Dmabuf;
use crate::surface::shm::{Layout, Memory, PoolId, XRGB8888};

impl Server {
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
        // Pixels of the buffer's upright picture, which the transform then
        // finds in the buffer.
        let turn = shown.transform;
        let upright = turn.turned((layout.width, layout.height));
        let column = |i: usize| sample(&sampling, 0, from.0 + i as i32, upright.0);
        let (first, last) = (column(0), column(wanted - 1));
        let y = sample(&sampling, 1, from.1, upright.1);
        let mapping = &resources.shm.pool_mut(pool)?.mapping;
        let opaque = layout.format == XRGB8888;
        let place = |(x, y): (i32, i32)| {
            layout.offset as usize + y as usize * layout.stride as usize + x as usize * 4
        };
        if !turn.is_normal() {
            // Neighbours here may lie far apart in the buffer: one by one.
            for (i, under) in into.iter_mut().take(wanted).enumerate() {
                let mut source = [0];
                let at = place(turn.texel((column(i), y), upright));
                mapping.read_words(at, &mut source).ok()?;
                *under = match opaque {
                    true => source[0],
                    false => composite(*under, source[0]),
                };
            }
            return Some(());
        }
        let start = place((first, y));
        let span = (last - first) as usize + 1;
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
