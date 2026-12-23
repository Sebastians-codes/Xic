//! A picture of our own that is drawn into and then sampled.

use ash::vk;
use layout::Size;

use super::super::device::Device;
use super::super::image::{colour_range, extent};
use super::super::pipeline::FORMAT;
use super::super::{Error, call};

pub struct Target {
    device: ash::Device,
    pub size: Size,
    pub raw: vk::Image,
    memory: vk::DeviceMemory,
    pub view: vk::ImageView,
}

impl Drop for Target {
    fn drop(&mut self) {
        // SAFETY: our own objects (null ones are ignored); nothing is in
        // flight when the renderer drops a picture.
        unsafe {
            self.device.destroy_image_view(self.view, None);
            self.device.destroy_image(self.raw, None);
            self.device.free_memory(self.memory, None);
        }
    }
}

impl Target {
    pub fn new(device: &Device, size: Size) -> Result<Self, Error> {
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(FORMAT)
            .extent(extent(size))
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED);
        let mut target = Target {
            device: device.raw.clone(),
            size,
            raw: vk::Image::null(),
            memory: vk::DeviceMemory::null(),
            view: vk::ImageView::null(),
        };
        // SAFETY: a live device; each object is kept in `target`, which
        // destroys it, and the memory is bound once.
        unsafe {
            target.raw = call("vkCreateImage", device.raw.create_image(&info, None))?;
            let needs = device.raw.get_image_memory_requirements(target.raw);
            target.memory = device.memory.allocate(
                needs,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
                vk::MemoryPropertyFlags::empty(),
            )?;
            call(
                "vkBindImageMemory",
                device.raw.bind_image_memory(target.raw, target.memory, 0),
            )?;
            let view = vk::ImageViewCreateInfo::default()
                .image(target.raw)
                .view_type(vk::ImageViewType::TYPE_2D)
                .format(FORMAT)
                .subresource_range(colour_range());
            target.view = call(
                "vkCreateImageView",
                device.raw.create_image_view(&view, None),
            )?;
        }
        Ok(target)
    }
}
