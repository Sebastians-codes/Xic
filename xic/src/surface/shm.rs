//! Shared-memory pools and the buffers cut from them: bounds checks, and how
//! long each lives. `M` is the mapping; the server brings a real one.

use crate::handles::Slots;

use super::BufferId;
use super::dmabuf::Dmabuf;
use super::pixel::Pixel;

/// The most pools one client may keep alive: each holds a mapping and a
/// descriptor.
pub const MAX_POOLS: usize = 64;

pub const ARGB8888: u32 = 0;
pub const XRGB8888: u32 = 1;
/// The pixel formats offered; both are four bytes a pixel.
pub const FORMATS: [u32; 2] = [ARGB8888, XRGB8888];
const PIXEL: i64 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub offset: i32,
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub format: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BufferError {
    Format,
    /// Offset, size or stride don't describe pixels inside the pool.
    Bounds,
}

impl Layout {
    pub fn check(&self, pool_size: usize) -> Result<(), BufferError> {
        if !FORMATS.contains(&self.format) {
            return Err(BufferError::Format);
        }
        let [offset, width, height, stride] =
            [self.offset, self.width, self.height, self.stride].map(i64::from);
        let sane = offset >= 0 && width > 0 && height > 0 && stride >= width * PIXEL;
        // At most 2^62 + 2^31: no overflow.
        let inside = sane && offset + stride * height <= pool_size as i64;
        match inside {
            true => Ok(()),
            false => Err(BufferError::Bounds),
        }
    }
}

/// A pool's slot. Reused only once nothing refers to it: its object is gone
/// and no buffer is left.
pub type PoolId = u32;

#[derive(Debug)]
pub struct Pool<M> {
    pub mapping: M,
    pub size: usize,
    /// Its `wl_shm_pool` object exists.
    alive: bool,
    buffers: usize,
}

/// Where a buffer's pixels are.
#[derive(Debug)]
pub enum Memory {
    Pool(PoolId),
    /// Shared with the GPU; the CPU cannot read it.
    Dmabuf(Box<Dmabuf>),
    /// Nowhere: it has one, of this colour.
    Pixel(Pixel),
}

#[derive(Debug)]
pub struct Buffer {
    pub layout: Layout,
    pub memory: Memory,
    /// Its `wl_buffer` object, while that exists.
    pub object: Option<u32>,
    /// Surfaces keeping its content.
    uses: u32,
}

/// One client's pools and buffers. A destroyed one stays as long as
/// something still needs its memory.
#[derive(Debug)]
pub struct Shm<M> {
    pools: Vec<Option<Pool<M>>>,
    buffers: Slots<Buffer>,
}

impl<M> Default for Shm<M> {
    fn default() -> Self {
        Shm {
            pools: Vec::new(),
            buffers: Slots::default(),
        }
    }
}

impl<M> Shm<M> {
    /// `None` when the client already keeps [`MAX_POOLS`].
    pub fn add_pool(&mut self, mapping: M, size: usize) -> Option<PoolId> {
        let free = self.pools.iter().position(Option::is_none);
        let at = match free {
            Some(at) => at,
            None if self.pools.len() < MAX_POOLS => {
                self.pools.push(None);
                self.pools.len() - 1
            }
            None => return None,
        };
        self.pools[at] = Some(Pool {
            mapping,
            size,
            alive: true,
            buffers: 0,
        });
        Some(at as PoolId)
    }

    pub fn pool(&self, id: PoolId) -> Option<&Pool<M>> {
        self.pools.get(id as usize)?.as_ref()
    }

    pub fn pool_mut(&mut self, id: PoolId) -> Option<&mut Pool<M>> {
        self.pools.get_mut(id as usize)?.as_mut()
    }

    pub fn pools(&self) -> usize {
        self.pools.iter().flatten().count()
    }

    pub fn destroy_pool(&mut self, id: PoolId) {
        if let Some(pool) = self.pool_mut(id) {
            pool.alive = false;
            self.sweep(id);
        }
    }

    fn sweep(&mut self, id: PoolId) {
        if let Some(slot) = self.pools.get_mut(id as usize)
            && slot.as_ref().is_some_and(|p| !p.alive && p.buffers == 0)
        {
            *slot = None;
        }
    }

    pub fn create_buffer(
        &mut self,
        pool: PoolId,
        layout: Layout,
        object: u32,
    ) -> Result<BufferId, BufferError> {
        let found = self.pool_mut(pool).ok_or(BufferError::Bounds)?;
        layout.check(found.size)?;
        found.buffers += 1;
        Ok(self.buffers.insert(Buffer {
            layout,
            memory: Memory::Pool(pool),
            object: Some(object),
            uses: 0,
        }))
    }

    /// A buffer made from a dmabuf, which no pool holds.
    pub fn add_dmabuf(&mut self, dmabuf: Dmabuf, object: u32) -> BufferId {
        let layout = Layout {
            offset: 0,
            width: dmabuf.width,
            height: dmabuf.height,
            stride: dmabuf.planes.first().map_or(0, |p| p.stride.cast_signed()),
            format: if dmabuf.opaque() { XRGB8888 } else { ARGB8888 },
        };
        self.buffers.insert(Buffer {
            layout,
            memory: Memory::Dmabuf(Box::new(dmabuf)),
            object: Some(object),
            uses: 0,
        })
    }

    /// A buffer of one pixel, with no memory behind it.
    pub fn add_pixel(&mut self, pixel: Pixel, object: u32) -> BufferId {
        self.buffers.insert(Buffer {
            layout: Layout {
                offset: 0,
                width: 1,
                height: 1,
                stride: PIXEL as i32,
                format: ARGB8888,
            },
            memory: Memory::Pixel(pixel),
            object: Some(object),
            uses: 0,
        })
    }

    pub fn buffer(&self, id: BufferId) -> Option<&Buffer> {
        self.buffers.get(id)
    }

    /// The client destroyed the `wl_buffer`.
    pub fn destroy_buffer(&mut self, id: BufferId) {
        if let Some(buffer) = self.buffers.get_mut(id) {
            buffer.object = None;
            self.collect(id);
        }
    }

    pub fn hold(&mut self, id: BufferId) {
        if let Some(buffer) = self.buffers.get_mut(id) {
            buffer.uses += 1;
        }
    }

    /// One keeper less. Returns the object to send `release` from, once
    /// nothing keeps the content.
    pub fn release(&mut self, id: BufferId) -> Option<u32> {
        let buffer = self.buffers.get_mut(id)?;
        buffer.uses = buffer.uses.saturating_sub(1);
        let free = (buffer.uses == 0).then_some(buffer.object).flatten();
        self.collect(id);
        free
    }

    fn collect(&mut self, id: BufferId) {
        let dead = self.buffers.get(id);
        if dead.is_some_and(|b| b.object.is_none() && b.uses == 0)
            && let Some(buffer) = self.buffers.remove(id)
            && let Memory::Pool(pool) = buffer.memory
        {
            if let Some(found) = self.pool_mut(pool) {
                found.buffers -= 1;
            }
            self.sweep(pool);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(offset: i32, width: i32, height: i32, stride: i32) -> Layout {
        Layout {
            offset,
            width,
            height,
            stride,
            format: XRGB8888,
        }
    }

    #[test]
    fn accepts_buffers_that_fit_their_pool() {
        assert_eq!(layout(0, 4, 4, 16).check(64), Ok(()));
        assert_eq!(layout(16, 4, 3, 16).check(64), Ok(()));
        assert_eq!(layout(0, 1, 1, 64).check(64), Ok(()));
    }

    #[test]
    fn rejects_buffers_outside_their_pool_or_impossible() {
        for bad in [
            layout(-4, 4, 4, 16),
            layout(4, 4, 4, 16),
            layout(0, 4, 5, 16),
            layout(0, 4, 4, 15),
            layout(0, 0, 4, 16),
            layout(0, 4, 0, 16),
            layout(0, -4, 4, 16),
            layout(0, i32::MAX, i32::MAX, i32::MAX),
            layout(i32::MAX, 1, 1, 4),
        ] {
            assert_eq!(bad.check(64), Err(BufferError::Bounds), "{bad:?}");
        }
        let odd = Layout {
            format: 7,
            ..layout(0, 1, 1, 4)
        };
        assert_eq!(odd.check(64), Err(BufferError::Format));
    }

    #[test]
    fn a_pool_lives_while_its_object_or_a_buffer_needs_it() {
        let mut shm = Shm::default();
        let pool = shm.add_pool((), 64).unwrap();
        let buffer = shm.create_buffer(pool, layout(0, 1, 1, 4), 9).unwrap();
        shm.hold(buffer);
        shm.destroy_pool(pool);
        shm.destroy_buffer(buffer);
        assert_eq!(shm.pools(), 1, "a surface still shows it");
        assert_eq!(shm.release(buffer), None, "no object left to tell");
        assert_eq!(shm.pools(), 0);
        assert!(shm.buffer(buffer).is_none());
    }

    #[test]
    fn release_is_told_when_the_last_keeper_lets_go() {
        let mut shm = Shm::default();
        let pool = shm.add_pool((), 64).unwrap();
        let buffer = shm.create_buffer(pool, layout(0, 1, 1, 4), 9).unwrap();
        shm.hold(buffer);
        shm.hold(buffer);
        assert_eq!(shm.release(buffer), None);
        assert_eq!(shm.release(buffer), Some(9));
    }

    #[test]
    fn accepts_pools_up_to_the_most_and_rejects_more() {
        let mut shm = Shm::default();
        let pools: Vec<_> = (0..MAX_POOLS).map(|_| shm.add_pool((), 4)).collect();
        assert!(pools.iter().all(Option::is_some));
        assert_eq!(shm.add_pool((), 4), None);
        shm.destroy_pool(0);
        assert_eq!(shm.add_pool((), 4), Some(0));
    }
}
