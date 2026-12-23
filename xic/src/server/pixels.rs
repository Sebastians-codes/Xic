//! Clients' pixels, for whatever draws a scene of them, and their dmabufs
//! while a frame reads them.

use std::os::fd::{AsFd, BorrowedFd};

use super::kept_pictures::Own;
use super::remains::{Remains, shown_buffer, shown_id};
use super::{Client, ClientId, Lent, Server, Slots};
use crate::backend::fence::{self, Access};
use crate::backend::mapping::Mapping;
use crate::log::Level;
use crate::render::cpu::{Host, Image, Pixels};
use crate::render::scene::{Content, Sampling, Scene, Shown, SurfaceKey};
use crate::surface::Effect;
use crate::surface::dmabuf::Dmabuf;
use crate::surface::shm::{Layout, Memory, Pool, XRGB8888};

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
        let (_, buffer) = shown_buffer(&self.clients, &self.shared.remains, key)?;
        match &buffer.memory {
            Memory::Dmabuf(dmabuf) => Some(dmabuf),
            Memory::Pool(_) | Memory::Pixel(_) => None,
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

/// The shared-memory buffer a surface shows: its layout and pool.
fn pooled<'a>(
    clients: &'a Slots<Client>,
    remains: &'a Remains,
    key: SurfaceKey,
) -> Option<(Layout, &'a Pool<Mapping>)> {
    let (shm, buffer) = shown_buffer(clients, remains, key)?;
    match buffer.memory {
        Memory::Pool(pool) => Some((buffer.layout, shm.pool(pool)?)),
        Memory::Dmabuf(_) | Memory::Pixel(_) => None,
    }
}

/// Reads rows straight from clients' pools.
pub struct ClientPixels<'a> {
    server: &'a mut Server,
    /// Clients whose memory was gone while reading.
    lost: Vec<ClientId>,
}

/// A row of one of our own pictures as a scene shows it, over `into`.
fn own(picture: &Own<'_>, shown: &Shown, size: (i32, i32), from: (i32, i32), into: &mut [u32]) {
    let sampling = shown.sampling(size);
    let wanted = into.len().min((size.0 - from.0).max(0) as usize);
    let row = sample(&sampling, 1, from.1, picture.height) * picture.width;
    for (i, under) in into.iter_mut().take(wanted).enumerate() {
        let x = sample(&sampling, 0, from.0 + i as i32, picture.width);
        if let Some(&over) = picture.pixels.get((row + x) as usize) {
            *under = match picture.opaque {
                true => over,
                false => composite(*under, over),
            };
        }
    }
}

/// A row of its own pixels, if it has all of it.
fn own_row(picture: &Own<'_>, (x, y): (i32, i32), into: &mut [u32]) -> bool {
    let fits = x >= 0 && y >= 0 && y < picture.height;
    let fits = fits && x.saturating_add(into.len() as i32) <= picture.width;
    let start = (y as usize) * picture.width as usize + x as usize;
    if !fits {
        return false;
    }
    let found = picture.pixels.get(start..start + into.len());
    found.map(|row| into.copy_from_slice(row)).is_some()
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
        let Server {
            clients,
            line,
            shared,
            ..
        } = &mut *self.server;
        if let Some(picture) = shared.own_picture(shown.key) {
            own(&picture, shown, size, from, into);
            return Some(());
        }
        // The CPU cannot read dmabufs.
        let Some((layout, pool)) = pooled(clients, &shared.remains, shown.key) else {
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
        let mapping = &pool.mapping;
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

    /// Raw pixels of a buffer row; `None` when the memory is gone.
    fn copy(&mut self, key: SurfaceKey, at: (i32, i32), into: &mut [u32]) -> Option<bool> {
        if let Some(picture) = self.server.shared.own_picture(key) {
            return Some(own_row(&picture, at, into));
        }
        let Some((layout, pool)) = pooled(&self.server.clients, &self.server.shared.remains, key)
        else {
            return Some(false);
        };
        let (x, y) = at;
        let width = into.len() as i32;
        if x < 0 || y < 0 || y >= layout.height || x.saturating_add(width) > layout.width {
            return Some(false);
        }
        let start = layout.offset as usize + y as usize * layout.stride as usize + x as usize * 4;
        pool.mapping.read_words(start, into).ok()?;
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
        if let Some(picture) = self.server.shared.own_picture(key) {
            return Some(Image {
                width: picture.width,
                height: picture.height,
                opaque: picture.opaque,
                import: None,
            });
        }
        if let Some(dmabuf) = self.server.dmabuf_of(key) {
            return Some(Image {
                width: dmabuf.width,
                height: dmabuf.height,
                opaque: dmabuf.opaque(),
                import: Some(dmabuf.serial),
            });
        }
        let (layout, _) = pooled(&self.server.clients, &self.server.shared.remains, key)?;
        Some(Image {
            width: layout.width,
            height: layout.height,
            opaque: layout.format == XRGB8888,
            import: None,
        })
    }

    fn host(&self, key: SurfaceKey) -> Option<Host<'_>> {
        let (layout, pool) = pooled(&self.server.clients, &self.server.shared.remains, key)?;
        let mapping = &pool.mapping;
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
        let server = &mut *self.server;
        let Some(buffer) = shown_id(&server.clients, &server.shared.remains, key) else {
            return;
        };
        if let Some(client) = server.clients.get_mut(key.client) {
            client.resources.shm.hold(buffer);
            server.pinned.push((key.client, buffer));
        }
    }

    fn proxy(&self) -> Option<ClientId> {
        self.server.shared.proxy
    }

    fn unpin(&mut self) {
        self.server.release_pins();
    }

    fn dmabuf(&self, key: SurfaceKey) -> Option<&Dmabuf> {
        self.server.dmabuf_of(key)
    }

    fn lend(&mut self, key: SurfaceKey) -> Option<Lent> {
        self.server.lend(key)
    }

    fn tears(&self, key: SurfaceKey) -> bool {
        self.server.tears(key)
    }

    fn app_of(&self, key: SurfaceKey) -> &str {
        self.server.app_of(key)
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
