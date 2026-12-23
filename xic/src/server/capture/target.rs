//! The buffer a capture is to be put in.

use std::io;
use std::sync::Arc;

use layout::{Rect, Size};

use super::Frame;
use crate::server::{ClientId, Data, Server};
use crate::surface::BufferId;
use crate::surface::dmabuf::{Dmabuf, Plane};
use crate::surface::shm::Memory;

/// Where the picture goes.
#[derive(Debug)]
pub enum Target {
    /// Shared memory, written by [`Server::capture_write`].
    Memory,
    /// A dmabuf to draw into, with descriptors of our own.
    Dmabuf(Dmabuf),
}

fn duplicate(dmabuf: &Dmabuf) -> io::Result<Dmabuf> {
    let plane = |p: &Plane| {
        Ok::<_, io::Error>(Plane {
            fd: Arc::new(p.fd.try_clone()?),
            offset: p.offset,
            stride: p.stride,
            // A descriptor of ours on the client's account while it is held.
            counted: p.counted.clone(),
        })
    };
    Ok(Dmabuf {
        serial: dmabuf.serial,
        width: dmabuf.width,
        height: dmabuf.height,
        fourcc: dmabuf.fourcc,
        modifier: dmabuf.modifier,
        planes: dmabuf.planes.iter().map(plane).collect::<io::Result<_>>()?,
        early: None,
    })
}

impl Server {
    /// The client, buffer and stale parts of the capture that waits in
    /// session `key`.
    fn waiting_capture(&self, key: u64) -> Option<(ClientId, BufferId, &[Rect])> {
        let sessions = &self.shared.captures.sessions;
        let session = sessions.iter().find(|s| s.key == key && s.waiting)?;
        let client = self.clients.get(session.client)?;
        let Data::CaptureFrame(frame) = client.resources.data(session.frame?) else {
            return None;
        };
        let Frame { buffer, damage, .. } = &**frame;
        Some((session.client, (*buffer)?, damage))
    }

    /// Where the waiting capture of `key` goes, with what the client says is
    /// stale there added to `stale`; `None` if its buffer is gone.
    pub fn capture_target(&self, key: u64, stale: &mut Vec<Rect>) -> Option<Target> {
        let (client, buffer, damage) = self.waiting_capture(key)?;
        let buffer = self.clients.get(client)?.resources.shm.buffer(buffer)?;
        // Destroyed by the client: not to be written to any more.
        buffer.object?;
        stale.extend_from_slice(damage);
        match &buffer.memory {
            Memory::Pool(_) => Some(Target::Memory),
            Memory::Dmabuf(dmabuf) => duplicate(dmabuf).ok().map(Target::Dmabuf),
            Memory::Pixel(_) => None,
        }
    }

    /// Writes the `areas` of a picture `size` large, rows after one another
    /// in `pixels`, into the shared memory the capture of `key` waits with.
    pub fn capture_write(
        &self,
        key: u64,
        areas: &[Rect],
        pixels: &[u32],
        size: Size,
    ) -> io::Result<()> {
        let gone = || io::Error::from(io::ErrorKind::NotFound);
        let (client, buffer, _) = self.waiting_capture(key).ok_or_else(gone)?;
        let shm = &self.clients.get(client).ok_or_else(gone)?.resources.shm;
        let buffer = shm.buffer(buffer).ok_or_else(gone)?;
        let Memory::Pool(pool) = buffer.memory else {
            return Err(gone());
        };
        let mapping = &shm.pool(pool).ok_or_else(gone)?.mapping;
        let layout = buffer.layout;
        let width = size.w.max(0).min(layout.width);
        let height = size.h.max(0).min(layout.height);
        // Whole rows that follow one another in both go in one write.
        let joined = width == size.w && layout.stride == width * 4;
        for area in areas {
            let x = area.loc.x.clamp(0, width);
            let right = area.right().clamp(x, width);
            let (top, bottom) = (area.loc.y.clamp(0, height), area.bottom().clamp(0, height));
            let rows = match joined && x == 0 && right == width {
                true if bottom > top => bottom - top,
                true => 0,
                false => 1,
            };
            let mut y = top;
            while y < bottom {
                let from = y as usize * size.w as usize + x as usize;
                let length = (rows.max(1) - 1) as usize * size.w as usize + (right - x) as usize;
                let run = pixels.get(from..from + length).ok_or_else(gone)?;
                let at = layout.offset as usize + y as usize * layout.stride as usize;
                mapping.write_words(at + x as usize * 4, run)?;
                y += rows.max(1);
            }
        }
        Ok(())
    }
}
