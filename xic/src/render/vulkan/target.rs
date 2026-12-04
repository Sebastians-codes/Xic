//! What a frame is drawn into and from: the image, the buffer of rectangles,
//! the indirect draw that counts them, and a buffer to read pixels back
//! into. Remade only when the size changes.

use ash::vk;
use layout::Size;

use super::device::Device;
use super::instances::Instance;
use super::pipeline::FORMAT;
use super::{Error, call};

/// The most rectangles in one frame.
pub const CAPACITY: usize = 1 << 16;

/// A buffer in memory we can see, mapped for as long as it lives.
pub struct Buffer {
    device: ash::Device,
    pub raw: vk::Buffer,
    memory: vk::DeviceMemory,
    mapped: *mut u8,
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
    fn new(device: &Device, length: usize, usage: vk::BufferUsageFlags) -> Result<Self, Error> {
        let info = vk::BufferCreateInfo::default()
            .size(length as u64)
            .usage(usage);
        // SAFETY: a live device, here and below.
        let raw = unsafe { device.raw.create_buffer(&info, None) };
        let mut buffer = Buffer {
            device: device.raw.clone(),
            raw: call("vkCreateBuffer", raw)?,
            memory: vk::DeviceMemory::null(),
            mapped: std::ptr::null_mut(),
        };
        // SAFETY: the buffer just made.
        let needs = unsafe { device.raw.get_buffer_memory_requirements(buffer.raw) };
        let seen = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        // Reading back is much faster from cached memory.
        let cached = match usage.contains(vk::BufferUsageFlags::TRANSFER_DST) {
            true => vk::MemoryPropertyFlags::HOST_CACHED,
            false => vk::MemoryPropertyFlags::empty(),
        };
        buffer.memory = device.allocate(needs, seen, cached)?;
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
}

pub struct Target {
    device: ash::Device,
    pub size: Size,
    pub image: vk::Image,
    memory: vk::DeviceMemory,
    pub view: vk::ImageView,
    pub rectangles: Buffer,
    pub indirect: Buffer,
    pub readback: Buffer,
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: our own objects (null ones are ignored); nothing is in
        // flight when the renderer drops a target.
        unsafe {
            self.device.destroy_image_view(self.view, None);
            self.device.destroy_image(self.image, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

impl Target {
    pub fn new(device: &Device, size: Size) -> Result<Self, Error> {
        let pixels = size.w.max(1) as usize * size.h.max(1) as usize;
        let use_as = vk::BufferUsageFlags::VERTEX_BUFFER;
        let mut target = Target {
            device: device.raw.clone(),
            size,
            image: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            rectangles: Buffer::new(device, CAPACITY * size_of::<Instance>(), use_as)?,
            indirect: Buffer::new(
                device,
                size_of::<vk::DrawIndirectCommand>(),
                vk::BufferUsageFlags::INDIRECT_BUFFER,
            )?,
            readback: Buffer::new(device, pixels * 4, vk::BufferUsageFlags::TRANSFER_DST)?,
        };
        target.make_image(device)?;
        Ok(target)
    }

    fn extent(&self) -> vk::Extent3D {
        vk::Extent3D {
            width: self.size.w.max(1) as u32,
            height: self.size.h.max(1) as u32,
            depth: 1,
        }
    }

    fn make_image(&mut self, device: &Device) -> Result<(), Error> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(FORMAT)
            .extent(self.extent())
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC);
        // SAFETY: a live device; each object is bound or viewed after it is
        // made, and kept in `self`, which destroys it.
        unsafe {
            self.image = call("vkCreateImage", device.raw.create_image(&info, None))?;
            let needs = device.raw.get_image_memory_requirements(self.image);
            self.memory = device.allocate(
                needs,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
                vk::MemoryPropertyFlags::empty(),
            )?;
            call(
                "vkBindImageMemory",
                device.raw.bind_image_memory(self.image, self.memory, 0),
            )?;
            let view = vk::ImageViewCreateInfo::default()
                .image(self.image)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(FORMAT)
                .subresource_range(colour_range());
            self.view = call(
                "vkCreateImageView",
                device.raw.create_image_view(&view, None),
            )?;
        }
        Ok(())
    }

    /// Writes the rectangle at `index`, below `CAPACITY`. The GPU must not
    /// be reading.
    pub fn put(&mut self, index: usize, rectangle: Instance) {
        assert!(index < CAPACITY);
        // SAFETY: the buffer holds `CAPACITY` instances and is mapped; the
        // index is within, and only we write while no frame is in flight.
        unsafe {
            self.rectangles
                .mapped
                .cast::<Instance>()
                .add(index)
                .write(rectangle);
        }
    }

    /// Sets how many rectangles the recorded draw takes.
    pub fn count(&mut self, instances: u32) {
        let draw = vk::DrawIndirectCommand {
            vertex_count: 6,
            instance_count: instances,
            first_vertex: 0,
            first_instance: 0,
        };
        // SAFETY: the mapped indirect buffer holds exactly one command.
        unsafe {
            self.indirect
                .mapped
                .cast::<vk::DrawIndirectCommand>()
                .write(draw);
        }
    }

    /// Copies out the pixels last read back, row after row.
    pub fn copy_pixels(&self, out: &mut Vec<u32>) {
        let length = self.size.w.max(1) as usize * self.size.h.max(1) as usize;
        out.clear();
        // SAFETY: the readback buffer holds `length` pixels, mapped and
        // coherent, and the copy into it has finished.
        let pixels =
            unsafe { std::slice::from_raw_parts(self.readback.mapped.cast::<u32>(), length) };
        out.extend_from_slice(pixels);
    }
}

pub fn colour_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange {
        aspect_mask: vk::ImageAspectFlags::COLOR,
        base_mip_level: 0,
        level_count: 1,
        base_array_layer: 0,
        layer_count: 1,
    }
}
