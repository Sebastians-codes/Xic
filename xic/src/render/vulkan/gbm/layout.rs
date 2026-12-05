//! Whether a buffer the allocator made is one the GPU can import and the
//! display be told of, and how it is laid out. Pure.

/// The most memory planes a layout has.
const MOST_PLANES: i32 = 4;
/// Bytes of one pixel of what we draw.
const PIXEL: u32 = 4;

/// What the allocator says of a buffer it made.
pub trait Allocated {
    fn modifier(&self) -> u64;
    fn planes(&self) -> i32;
    /// Names the memory a plane is in.
    fn memory(&self, plane: i32) -> u64;
    fn offset(&self, plane: i32) -> u32;
    fn stride(&self, plane: i32) -> u32;
}

#[derive(Debug, PartialEq, Eq)]
pub struct Layout {
    pub modifier: u64,
    /// Offset and stride of each memory plane.
    pub planes: Vec<(u32, u32)>,
}

/// The layout of `buffer`, `width` pixels wide, asked for in one of
/// `wanted`; `gpu` is how many planes the GPU takes each modifier to have.
pub fn read(
    buffer: &impl Allocated,
    width: u32,
    wanted: &[u64],
    gpu: &[(u64, u32)],
) -> Result<Layout, &'static str> {
    let modifier = buffer.modifier();
    if !wanted.contains(&modifier) {
        return Err("it is in a layout that was not asked for");
    }
    let count = buffer.planes();
    let expected = gpu.iter().find(|g| g.0 == modifier).map(|g| g.1);
    if !(1..=MOST_PLANES).contains(&count) || expected != u32::try_from(count).ok() {
        return Err("it has other planes than the GPU takes");
    }
    // One memory binding holds the whole image.
    if (1..count).any(|plane| buffer.memory(plane) != buffer.memory(0)) {
        return Err("its planes are in several buffers");
    }
    if u64::from(buffer.stride(0)) < u64::from(width) * u64::from(PIXEL) {
        return Err("its rows are shorter than the picture's");
    }
    let planes = (0..count).map(|p| (buffer.offset(p), buffer.stride(p)));
    Ok(Layout {
        modifier,
        planes: planes.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An allocator's buffer made up.
    #[derive(Clone)]
    struct Fake {
        modifier: u64,
        /// Memory, offset and stride of each plane.
        planes: Vec<(u64, u32, u32)>,
    }

    impl Allocated for Fake {
        fn modifier(&self) -> u64 {
            self.modifier
        }
        fn planes(&self) -> i32 {
            self.planes.len() as i32
        }
        fn memory(&self, plane: i32) -> u64 {
            self.planes[plane as usize].0
        }
        fn offset(&self, plane: i32) -> u32 {
            self.planes[plane as usize].1
        }
        fn stride(&self, plane: i32) -> u32 {
            self.planes[plane as usize].2
        }
    }

    const BLOCK: u64 = 0x300_0000_0060_6014;
    const GPU: [(u64, u32); 2] = [(BLOCK, 1), (7, 2)];

    fn good() -> Fake {
        Fake {
            modifier: BLOCK,
            planes: vec![(1, 0, 10240)],
        }
    }

    #[test]
    fn accepts_a_buffer_in_a_wanted_layout_with_every_plane_in_one_memory() {
        let found = read(&good(), 2560, &[0, BLOCK], &GPU).unwrap();
        assert_eq!((found.modifier, found.planes), (BLOCK, vec![(0, 10240)]));
        let two = Fake {
            modifier: 7,
            planes: vec![(3, 0, 64), (3, 4096, 32)],
        };
        let found = read(&two, 16, &[7], &GPU).unwrap();
        assert_eq!(found.planes, [(0, 64), (4096, 32)]);
    }

    #[test]
    fn rejects_other_layouts_other_planes_split_memory_and_short_rows() {
        assert!(read(&good(), 2560, &[7], &GPU).is_err());
        assert!(read(&good(), 2561, &[BLOCK], &GPU).is_err());
        assert!(read(&good(), 2560, &[BLOCK], &[(BLOCK, 2)]).is_err());
        assert!(read(&good(), 2560, &[BLOCK], &[]).is_err());
        let mut none = good();
        none.planes.clear();
        assert!(read(&none, 2560, &[BLOCK], &[(BLOCK, 0)]).is_err());
        let split = Fake {
            modifier: 7,
            planes: vec![(3, 0, 64), (4, 4096, 32)],
        };
        assert!(read(&split, 16, &[7], &GPU).is_err());
    }
}
