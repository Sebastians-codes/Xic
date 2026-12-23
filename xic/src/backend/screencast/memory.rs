//! The buffers pictures go in: dmabufs from the GPU's allocator, in a layout
//! xic draws and the viewer reads, or shared memory.

use std::io;
use std::rc::Rc;

use layout::Size;
use pipewire::parameter;

use crate::backend::drm_node::DrmNode;
use crate::backend::pipewire::Plane;
use crate::backend::shm;
use crate::log::Level;
use crate::render::vulkan::gbm::{Buffer, Gbm, LIBRARY, layout::Allocated};

/// The most planes a buffer is taken with.
const MOST_PLANES: i32 = 4;
/// Bytes of one pixel.
const PIXEL: u32 = 4;

#[derive(Default)]
pub struct Memory {
    gbm: Option<Rc<Gbm>>,
}

fn bytes(stride: u32, size: Size) -> io::Result<u32> {
    let bytes = stride.checked_mul(size.h.max(0) as u32);
    let bytes = bytes.filter(|&b| i32::try_from(b).is_ok());
    bytes.ok_or_else(|| io::Error::other("a picture too large to share"))
}

/// The stride and bytes of a picture in shared memory.
pub fn plain(size: Size) -> io::Result<(u32, u32)> {
    let stride = (size.w.max(0) as u32).checked_mul(PIXEL);
    let stride = stride.ok_or_else(|| io::Error::other("a picture too wide to share"))?;
    Ok((stride, bytes(stride, size)?))
}

/// Whether we can describe `buffer`: all of it lies in one memory.
fn whole(buffer: &impl Allocated) -> bool {
    let planes = buffer.planes();
    let first = buffer.memory(0);
    (1..=MOST_PLANES).contains(&planes) && (1..planes).all(|p| buffer.memory(p) == first)
}

impl Memory {
    /// On the GPU xic draws with; none where it takes no dmabufs or the
    /// allocator is missing.
    pub fn on(device: Option<u64>) -> Self {
        let node = device.map(DrmNode::from_device);
        let gbm = node.and_then(|node| {
            let opened = Gbm::open(LIBRARY, node);
            let why = |e| crate::log!(Level::Warn, "sharing through shared memory: {e}");
            opened.map_err(why).ok()
        });
        Memory { gbm }
    }

    /// Whether dmabufs can be made at all.
    pub fn is_gpu(&self) -> bool {
        self.gbm.is_some()
    }

    fn allocate(&self, size: Size, layouts: &[u64]) -> Option<Buffer> {
        let made = self.gbm.as_ref()?.allocate(size, layouts).ok()?;
        (whole(&made) && layouts.contains(&made.modifier())).then_some(made)
    }

    /// The best of `layouts` for a picture of `size`, and its planes.
    pub fn choose(&self, size: Size, layouts: &[u64]) -> Option<(u64, i32)> {
        let made = self.allocate(size, layouts)?;
        Some((made.modifier(), made.planes()))
    }

    /// A buffer in the memory agreed on.
    pub fn make(&self, size: Size, memory: &parameter::Memory) -> io::Result<Vec<Plane>> {
        let parameter::Memory::Dmabuf(layout) = memory else {
            let (stride, size) = plain(size)?;
            return Ok(vec![Plane {
                dmabuf: false,
                descriptor: shm::anonymous(size.into())?,
                offset: 0,
                stride,
                size,
            }]);
        };
        let made = self.allocate(size, &[*layout]);
        let made = made.ok_or_else(|| io::Error::other("the GPU makes no such buffer"))?;
        let plane = |index| {
            let stride = made.stride(index);
            Ok(Plane {
                dmabuf: true,
                descriptor: made.export().map_err(io::Error::other)?,
                offset: made.offset(index),
                stride,
                size: bytes(stride, size)?,
            })
        };
        (0..made.planes()).map(plane).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Made(Vec<u64>);

    impl Allocated for Made {
        fn modifier(&self) -> u64 {
            7
        }
        fn planes(&self) -> i32 {
            self.0.len() as i32
        }
        fn memory(&self, plane: i32) -> u64 {
            self.0.get(plane as usize).copied().unwrap_or(0)
        }
        fn offset(&self, _: i32) -> u32 {
            0
        }
        fn stride(&self, _: i32) -> u32 {
            256
        }
    }

    #[test]
    fn accepts_a_buffer_whose_planes_lie_in_one_memory() {
        assert!(whole(&Made(vec![3])));
        assert!(whole(&Made(vec![3, 3])));
    }

    #[test]
    fn rejects_a_buffer_spread_over_memories_or_of_no_or_too_many_planes() {
        assert!(!whole(&Made(vec![3, 4])));
        assert!(!whole(&Made(vec![])));
        assert!(!whole(&Made(vec![3; 5])));
    }

    #[test]
    fn a_picture_too_large_to_count_is_an_error() {
        assert_eq!(plain(Size { w: 64, h: 2 }).unwrap(), (256, 512));
        let huge = Size {
            w: 1 << 20,
            h: 1 << 20,
        };
        assert!(plain(huge).is_err());
    }

    #[test]
    fn without_a_gpu_buffers_are_shared_memory() {
        let memory = Memory::on(None);
        let size = Size { w: 64, h: 2 };
        assert!(!memory.is_gpu() && memory.choose(size, &[7]).is_none());
        let made = memory.make(size, &parameter::Memory::Plain).unwrap();
        assert!(matches!(
            made[..],
            [Plane {
                dmabuf: false,
                stride: 256,
                ..
            }]
        ));
        assert!(memory.make(size, &parameter::Memory::Dmabuf(7)).is_err());
    }
}
