//! Images a display can show as they are: their memory is allocated by GBM
//! (`library`), its layout checked (`layout`, pure), and imported as a Vulkan
//! image in that very modifier and pitch. The TTY backend's images and the
//! buffers nested xic hands its host are made so.

pub mod layout;
#[allow(unsafe_code)]
mod library;

use std::fs::File;
use std::os::fd::OwnedFd;
use std::rc::Rc;

use ::layout::Size;
use ash::vk;

use super::device::Device;
use super::export::{self, Export, Made};
use super::image::extent;
use super::pipeline::FORMAT;
use super::{Error, call, import};

pub use library::{Buffer, Gbm, LIBRARY};

/// Has the buffers allocated on `card`, the descriptor of the display that
/// scans them out, rather than on the GPU's render node. To be said before the
/// first one; later it changes nothing.
pub fn allocate_on(device: &Device, card: OwnedFd) -> Result<(), Error> {
    if device.buffers.get().is_none() {
        let opened = Gbm::on(LIBRARY, File::from(card)).map_err(Error::NoBuffers)?;
        device.buffers.get_or_init(|| opened);
    }
    Ok(())
}

/// The allocator on the device's GPU, on its render node unless told
/// otherwise, opened when first asked for.
fn allocator(device: &Device) -> Result<&Rc<Gbm>, Error> {
    if let Some(open) = device.buffers.get() {
        return Ok(open);
    }
    let node = device.gpu.render;
    let node = node.ok_or_else(|| Error::NoBuffers("the GPU names no render node".to_owned()))?;
    let opened = Gbm::open(LIBRARY, node).map_err(Error::NoBuffers)?;
    Ok(device.buffers.get_or_init(|| opened))
}

/// An image over a new buffer of `size` in one of `modifiers`, its memory
/// yet to be bound, and what a display or a host needs to know of it.
pub fn create(device: &Device, size: Size, modifiers: &[u64]) -> Result<(Made, Export), Error> {
    let gbm = allocator(device)?;
    let buffer = gbm.allocate(size, modifiers).map_err(Error::NoBuffers)?;
    let width = size.w.max(1) as u32;
    let gpu = export::modifiers(device);
    let found = layout::read(&buffer, width, modifiers, &gpu);
    let found = found.map_err(|why| Error::NoBuffers(why.to_owned()))?;
    let fd = buffer.export().map_err(Error::NoBuffers)?;
    let planes: Vec<vk::SubresourceLayout> = found
        .planes
        .iter()
        .map(|&(offset, stride)| {
            vk::SubresourceLayout::default()
                .offset(offset.into())
                .row_pitch(stride.into())
        })
        .collect();
    let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(found.modifier)
        .plane_layouts(&planes);
    let handle = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(handle);
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(FORMAT)
        .extent(extent(size))
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
        .push_next(&mut explicit)
        .push_next(&mut external);
    // SAFETY: a live device with the extensions; the layout is the one the
    // allocator gave the buffer.
    let image = call("vkCreateImage", unsafe {
        device.raw.create_image(&info, None)
    })?;
    // Bound with the rest of the image, as the caller finishes it.
    match import::memory(&device.memory, image, &fd) {
        Ok(memory) => {
            let export = Export {
                fd,
                modifier: found.modifier,
                planes: found.planes,
            };
            // The image and the dmabuf hold the memory now.
            drop(buffer);
            Ok((Made { image, memory }, export))
        }
        Err(error) => {
            // SAFETY: made above and not handed out.
            unsafe { device.raw.destroy_image(image, None) };
            Err(error)
        }
    }
}
