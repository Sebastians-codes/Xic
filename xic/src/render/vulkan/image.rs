//! An image frames are drawn into, with the commands recorded for it: one of
//! our own to read back from, or one shared with the host as a dmabuf.

use ash::vk;
use layout::Size;

use super::ahead::Order;
use super::device::Device;
use super::export::{self, Export};
use super::gbm;
use super::pipeline::FORMAT;
use super::{Error, call, import};
use crate::surface::dmabuf::Dmabuf;

pub struct Image {
    device: ash::Device,
    pool: vk::CommandPool,
    pub size: Size,
    pub raw: vk::Image,
    memory: vk::DeviceMemory,
    pub view: vk::ImageView,
    /// Draws into this image; recorded once.
    pub draw: vk::CommandBuffer,
    /// Gives it its first layout, ahead of the first draw: submitted with
    /// that, so making an image waits for nothing.
    pub first: vk::CommandBuffer,
    /// Nothing has been drawn into it yet.
    pub fresh: bool,
    /// It belongs to the host between frames.
    pub shared: bool,
    /// Every draw starts from nothing, rather than from what it held.
    pub cleared: bool,
    /// It rests ready to be sampled, rather than copied from.
    sampled: bool,
}

impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: our own objects (null ones are ignored); nothing is in
        // flight when the renderer drops an image.
        unsafe {
            if self.draw != vk::CommandBuffer::null() {
                self.device
                    .free_command_buffers(self.pool, &[self.draw, self.first]);
            }
            self.device.destroy_image_view(self.view, None);
            self.device.destroy_image(self.raw, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

pub fn extent(size: Size) -> vk::Extent3D {
    vk::Extent3D {
        width: size.w.max(1) as u32,
        height: size.h.max(1) as u32,
        depth: 1,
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

impl Image {
    fn empty(device: &Device, pool: vk::CommandPool, size: Size, shared: bool) -> Self {
        Image {
            device: device.raw.clone(),
            pool,
            size,
            raw: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
            draw: vk::CommandBuffer::null(),
            first: vk::CommandBuffer::null(),
            fresh: true,
            shared,
            cleared: false,
            sampled: false,
        }
    }

    /// The place of an image let go: nothing, until another takes it.
    pub fn vacant(device: &Device, pool: vk::CommandPool) -> Self {
        Self::empty(device, pool, Size::default(), true)
    }

    pub fn is_vacant(&self) -> bool {
        self.raw == vk::Image::null()
    }

    /// An image of our own, which pixels can be copied out of.
    pub fn offscreen(device: &Device, pool: vk::CommandPool, size: Size) -> Result<Self, Error> {
        let image = Self::empty(device, pool, size, false);
        image.allocated(device, vk::ImageUsageFlags::TRANSFER_SRC)
    }

    /// An image of our own, which the shader can sample.
    pub fn sampled(device: &Device, pool: vk::CommandPool, size: Size) -> Result<Self, Error> {
        let mut image = Self::empty(device, pool, size, false);
        image.sampled = true;
        image.allocated(device, vk::ImageUsageFlags::SAMPLED)
    }

    /// With memory of the GPU's, to be drawn into and used as `then` says.
    fn allocated(mut self, device: &Device, then: vk::ImageUsageFlags) -> Result<Self, Error> {
        let image = &mut self;
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(FORMAT)
            .extent(extent(image.size))
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | then);
        // SAFETY: a live device; each object is kept in `image`, which
        // destroys it.
        unsafe {
            image.raw = call("vkCreateImage", device.raw.create_image(&info, None))?;
            let needs = device.raw.get_image_memory_requirements(image.raw);
            image.memory = device.memory.allocate(
                needs,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
                vk::MemoryPropertyFlags::empty(),
            )?;
        }
        image.finish(device)?;
        Ok(self)
    }

    /// An image in one of the `modifiers` the display or the host takes, in
    /// memory GBM allocates for scanout, and its dmabuf.
    pub fn shared(
        device: &Device,
        pool: vk::CommandPool,
        size: Size,
        modifiers: &[u64],
    ) -> Result<(Self, Export), Error> {
        let mut image = Self::empty(device, pool, size, true);
        let (made, export) = gbm::create(device, size, modifiers)?;
        (image.raw, image.memory) = (made.image, made.memory);
        image.finish(device)?;
        Ok((image, export))
    }

    /// A client's dmabuf to draw into, which rests with the client as a
    /// shared image does with the host.
    pub fn target(device: &Device, pool: vk::CommandPool, dmabuf: &Dmabuf) -> Result<Self, Error> {
        let unusable = Error::Call(
            "drawing into a dmabuf",
            vk::Result::ERROR_FORMAT_NOT_SUPPORTED,
        );
        let usable = export::modifiers(device);
        let drawable = usable.iter().any(|&(m, _)| m == dmabuf.modifier);
        if !drawable || import::format(dmabuf.fourcc) != Some(FORMAT) {
            return Err(unusable);
        }
        let size = Size {
            w: dmabuf.width,
            h: dmabuf.height,
        };
        let mut image = Self::empty(device, pool, size, true);
        let order = Order::of(dmabuf);
        let copied = device.memory.copied.written(FORMAT, dmabuf.modifier);
        let usage = vk::ImageUsageFlags::COLOR_ATTACHMENT | copied;
        let made = import::create(&device.memory, &order, usage)?;
        (image.raw, image.memory) = (made.image, made.memory);
        image.view_and_buffers(device)?;
        Ok(image)
    }

    /// Binds the memory, makes the view and the command buffers.
    fn finish(&mut self, device: &Device) -> Result<(), Error> {
        // SAFETY: the image and memory made for it, bound once.
        unsafe {
            call(
                "vkBindImageMemory",
                device.raw.bind_image_memory(self.raw, self.memory, 0),
            )?;
        }
        self.view_and_buffers(device)
    }

    fn view_and_buffers(&mut self, device: &Device) -> Result<(), Error> {
        let view = vk::ImageViewCreateInfo::default()
            .image(self.raw)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(FORMAT)
            .subresource_range(colour_range());
        let buffers = vk::CommandBufferAllocateInfo::default()
            .command_pool(self.pool)
            .command_buffer_count(2);
        // SAFETY: the image made and bound above.
        unsafe {
            self.view = call(
                "vkCreateImageView",
                device.raw.create_image_view(&view, None),
            )?;
            let buffers = call(
                "vkAllocateCommandBuffers",
                device.raw.allocate_command_buffers(&buffers),
            )?;
            (self.draw, self.first) = (buffers[0], buffers[1]);
        }
        Ok(())
    }

    /// The layout the image rests in between frames.
    pub fn rest(&self) -> vk::ImageLayout {
        match (self.shared, self.sampled) {
            (true, _) => vk::ImageLayout::GENERAL,
            (false, true) => vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            (false, false) => vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
        }
    }
}
