//! Buffers in memory we can see: the rectangles of a frame, the indirect draw
//! that counts them, pixels read back and pixels on their way to textures.

use ash::vk;

use super::device::Device;
use super::instances::Instance;
use super::{Error, call};

/// The most rectangles in one frame.
pub const CAPACITY: usize = 1 << 16;
/// Room is made for this many at first, and for more when a frame has more:
/// the memory is mapped, so it counts as ours.
const FIRST: usize = 1 << 10;

/// A buffer mapped for as long as it lives.
pub struct Buffer {
    device: ash::Device,
    pub raw: vk::Buffer,
    memory: vk::DeviceMemory,
    mapped: *mut u32,
    /// Its length in 32-bit words.
    pub words: usize,
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: our own objects (null ones are ignored), unused once the
        // renderer has waited for its frame. Freeing memory unmaps it.
        unsafe {
            self.device.destroy_buffer(self.raw, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

impl Buffer {
    /// Room for `words` 32-bit words.
    pub fn new(device: &Device, words: usize, usage: vk::BufferUsageFlags) -> Result<Self, Error> {
        let words = words.max(1);
        let info = vk::BufferCreateInfo::default()
            .size(words as u64 * 4)
            .usage(usage);
        // SAFETY: a live device, here and below.
        let raw = unsafe { device.raw.create_buffer(&info, None) };
        let mut buffer = Buffer {
            device: device.raw.clone(),
            raw: call("vkCreateBuffer", raw)?,
            memory: vk::DeviceMemory::null(),
            mapped: std::ptr::null_mut(),
            words,
        };
        // SAFETY: the buffer just made.
        let needs = unsafe { device.raw.get_buffer_memory_requirements(buffer.raw) };
        let seen = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        // Reading back is much faster from cached memory.
        let cached = match usage.contains(vk::BufferUsageFlags::TRANSFER_DST) {
            true => vk::MemoryPropertyFlags::HOST_CACHED,
            false => vk::MemoryPropertyFlags::empty(),
        };
        buffer.memory = device.memory.allocate(needs, seen, cached)?;
        // SAFETY: memory allocated for this buffer, mapped once, whole.
        let mapped = unsafe {
            call(
                "vkBindBufferMemory",
                device.raw.bind_buffer_memory(buffer.raw, buffer.memory, 0),
            )?;
            call(
                "vkMapMemory",
                device.raw.map_memory(
                    buffer.memory,
                    0,
                    vk::WHOLE_SIZE,
                    vk::MemoryMapFlags::empty(),
                ),
            )?
        };
        buffer.mapped = mapped.cast();
        Ok(buffer)
    }

    /// The contents. The GPU must not be using the buffer.
    pub fn words(&mut self) -> &mut [u32] {
        // SAFETY: `words` words are mapped, coherent and aligned for u32; the
        // renderer touches them only with no submission using them.
        unsafe { std::slice::from_raw_parts_mut(self.mapped, self.words) }
    }
}

/// What every frame is drawn from.
pub struct Frame {
    pub rectangles: Buffer,
    /// How many rectangles there is room for.
    pub room: usize,
    pub indirect: Buffer,
}

const INSTANCE_WORDS: usize = size_of::<Instance>() / 4;
const DRAW_WORDS: usize = size_of::<vk::DrawIndirectCommand>() / 4;

impl Frame {
    pub fn new(device: &Device) -> Result<Self, Error> {
        Ok(Frame {
            rectangles: Self::rectangles(device, FIRST)?,
            room: FIRST,
            indirect: Buffer::new(device, DRAW_WORDS, vk::BufferUsageFlags::INDIRECT_BUFFER)?,
        })
    }

    fn rectangles(device: &Device, room: usize) -> Result<Buffer, Error> {
        let usage = vk::BufferUsageFlags::VERTEX_BUFFER;
        Buffer::new(device, room * INSTANCE_WORDS, usage)
    }

    /// Makes room for `count` rectangles, at most `CAPACITY`. The GPU must be
    /// idle, and the draws recorded with the old buffer recorded again.
    pub fn grow(&mut self, device: &Device, count: usize) -> Result<(), Error> {
        let room = count.next_power_of_two().min(CAPACITY);
        self.rectangles = Self::rectangles(device, room)?;
        self.room = room;
        Ok(())
    }

    /// Writes the rectangle at `index`, below `room`.
    pub fn put(&mut self, index: usize, instance: Instance) {
        let at = &mut self.rectangles.words()[index * INSTANCE_WORDS..][..INSTANCE_WORDS];
        let [x, y, w, h] = instance.rect.map(i32::cast_unsigned);
        let [sx, sy] = instance.source;
        let [dx, dy] = instance.step;
        let colour = u32::from_le_bytes(instance.colour);
        let (texture, mode) = (instance.texture, instance.mode);
        let [ox, oy, ow, oh] = instance.shape.map(i32::cast_unsigned);
        let round = instance.round;
        at.copy_from_slice(&[
            x, y, w, h, colour, sx, sy, dx, dy, texture, mode, ox, oy, ow, oh, round,
        ]);
    }

    /// Sets how many rectangles the recorded draw takes.
    pub fn count(&mut self, instances: u32) {
        // vertexCount, instanceCount, firstVertex, firstInstance.
        self.indirect.words().copy_from_slice(&[6, instances, 0, 0]);
    }
}
