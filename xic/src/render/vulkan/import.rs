//! A client's dmabuf as an image the shader samples where it is: nothing is
//! copied.

use std::fs::File;
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd};
use std::os::unix::fs::MetadataExt;

use ash::vk;
use layout::Size;

use super::ahead::{Driver, Handles, Order};
use super::allocator::{Allocator, Copied};
use super::device::Device;
use super::image::{colour_range, extent};
use super::pipeline::FORMAT;
use super::{Error, call};
use crate::surface::dmabuf::{ABGR, ARGB, Offered, XBGR, XRGB};

/// The Vulkan format with a DRM fourcc's bytes.
pub fn format(fourcc: u32) -> Option<vk::Format> {
    match fourcc {
        ARGB | XRGB => Some(vk::Format::B8G8R8A8_UNORM),
        ABGR | XBGR => Some(vk::Format::R8G8B8A8_UNORM),
        _ => None,
    }
}

/// Every format and modifier the GPU can sample.
pub fn sampled(device: &Device) -> Vec<Offered> {
    let mut offered = Vec::new();
    for fourcc in crate::surface::dmabuf::FOURCCS {
        let Some(format) = format(fourcc) else {
            continue;
        };
        let found = super::export::of(device, format, vk::FormatFeatureFlags::SAMPLED_IMAGE);
        let drawable = match fourcc {
            XRGB => super::export::modifiers(device),
            _ => Vec::new(),
        };
        offered.extend(found.into_iter().map(|(modifier, planes)| Offered {
            fourcc,
            modifier,
            planes,
            drawable: drawable.iter().any(|&(m, _)| m == modifier),
        }));
    }
    offered
}

/// What the GPU's copy engine takes of clients' buffers.
pub fn copied(instance: &ash::Instance, physical: vk::PhysicalDevice) -> Copied {
    use vk::FormatFeatureFlags as Can;
    let with = |formats: &[vk::Format], wanted| {
        let of = |&format| {
            let found = super::export::on(instance, physical, format, wanted);
            found
                .into_iter()
                .map(move |(modifier, _)| (format, modifier))
        };
        formats.iter().flat_map(of).collect()
    };
    let sampled = [vk::Format::B8G8R8A8_UNORM, vk::Format::R8G8B8A8_UNORM];
    Copied {
        from: with(&sampled, Can::SAMPLED_IMAGE | Can::TRANSFER_SRC),
        into: with(&[FORMAT], Can::COLOR_ATTACHMENT | Can::TRANSFER_DST),
    }
}

/// Whether the planes are one dmabuf, as the single memory binding needs.
fn one_buffer(dmabuf: &Order) -> bool {
    let inode = |fd: &OwnedFd| {
        let file = File::from(fd.try_clone().ok()?);
        file.metadata().ok().map(|m| (m.dev(), m.ino()))
    };
    let mut planes = dmabuf.planes.iter();
    let first = planes.next().and_then(|p| inode(&p.fd));
    first.is_some() && planes.all(|p| inode(&p.fd) == first)
}

/// What an import makes; the caller keeps and destroys it.
pub struct Imported {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
}

/// The image over a client's dmabuf, in the layout the client described, for
/// `usage`.
pub fn create(
    memory: &Allocator,
    dmabuf: &Order,
    usage: vk::ImageUsageFlags,
) -> Result<Imported, Error> {
    let unusable = Error::Call("importing a dmabuf", vk::Result::ERROR_FORMAT_NOT_SUPPORTED);
    let format = format(dmabuf.fourcc).ok_or(unusable)?;
    if !one_buffer(dmabuf) {
        return Err(Error::Call(
            "importing planes of several dmabufs",
            vk::Result::ERROR_FEATURE_NOT_PRESENT,
        ));
    }
    let planes: Vec<vk::SubresourceLayout> = dmabuf
        .planes
        .iter()
        .map(|plane| {
            vk::SubresourceLayout::default()
                .offset(u64::from(plane.offset))
                .row_pitch(u64::from(plane.stride))
        })
        .collect();
    let mut explicit = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(dmabuf.modifier)
        .plane_layouts(&planes);
    let handle = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(handle);
    let size = Size {
        w: dmabuf.width,
        h: dmabuf.height,
    };
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(format)
        .extent(extent(size))
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(usage)
        .push_next(&mut explicit)
        .push_next(&mut external);
    // SAFETY: a live device with the extensions; the params were checked
    // against what the device offers.
    let image = unsafe { memory.raw.create_image(&info, None) };
    let image = call("vkCreateImage", image)?;
    let bound = dmabuf.planes.first().ok_or(Error::NoFrame);
    match bound.and_then(|first| bind(memory, image, &first.fd)) {
        Ok(memory) => Ok(Imported { image, memory }),
        Err(error) => {
            // SAFETY: made above and not handed out.
            unsafe { memory.raw.destroy_image(image, None) };
            Err(error)
        }
    }
}

/// Imports a dmabuf's memory for `image` and binds it.
fn bind(device: &Allocator, image: vk::Image, dmabuf: &OwnedFd) -> Result<vk::DeviceMemory, Error> {
    let memory = memory(device, image, dmabuf)?;
    // SAFETY: memory imported for this image, bound once.
    let bound = unsafe { device.raw.bind_image_memory(image, memory, 0) };
    if let Err(result) = bound {
        // SAFETY: allocated above and not handed out.
        unsafe { device.raw.free_memory(memory, None) };
        return Err(Error::Call("vkBindImageMemory", result));
    }
    Ok(memory)
}

/// Imports a dmabuf's memory for `image`, which the caller binds.
pub(super) fn memory(
    device: &Allocator,
    image: vk::Image,
    dmabuf: &OwnedFd,
) -> Result<vk::DeviceMemory, Error> {
    let handle = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let gone = Error::Call("duplicating a dmabuf", vk::Result::ERROR_TOO_MANY_OBJECTS);
    let fd = dmabuf.try_clone().map_err(|_| gone)?;
    let mut properties = vk::MemoryFdPropertiesKHR::default();
    // SAFETY: a descriptor we own; the call does not take it.
    call("vkGetMemoryFdPropertiesKHR", unsafe {
        device
            .dmabufs
            .get_memory_fd_properties(handle, fd.as_raw_fd(), &mut properties)
    })?;
    // SAFETY: the image just made.
    let mut needs = unsafe { device.raw.get_image_memory_requirements(image) };
    needs.memory_type_bits &= properties.memory_type_bits;
    let index = device.memory_type(
        needs,
        vk::MemoryPropertyFlags::empty(),
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
    )?;
    let raw = fd.into_raw_fd();
    let mut import = vk::ImportMemoryFdInfoKHR::default()
        .handle_type(handle)
        .fd(raw);
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
    let info = vk::MemoryAllocateInfo::default()
        .push_next(&mut import)
        .push_next(&mut dedicated);
    let memory = device.allocate_with(needs, index, info);
    let memory = memory.inspect_err(|_| {
        // SAFETY: a failed import leaves the descriptor ours: close it.
        drop(unsafe { OwnedFd::from_raw_fd(raw) });
    })?;
    Ok(memory)
}

/// The view the shader samples `image` through.
pub fn view(
    device: &ash::Device,
    image: vk::Image,
    format: vk::Format,
) -> Result<vk::ImageView, Error> {
    let info = vk::ImageViewCreateInfo::default()
        .image(image)
        .view_type(vk::ImageViewType::TYPE_2D)
        .format(format)
        .subresource_range(colour_range());
    // SAFETY: a live device and a bound image of it.
    call("vkCreateImageView", unsafe {
        device.create_image_view(&info, None)
    })
}

/// A client's dmabuf, ready to be sampled.
pub fn texture(memory: &Allocator, order: &Order) -> Result<Handles, Error> {
    let format = format(order.fourcc).ok_or(Error::NoFrame)?;
    let copied = memory.copied.read(format, order.modifier);
    let made = create(memory, order, vk::ImageUsageFlags::SAMPLED | copied)?;
    let mut handles = Handles {
        image: made.image,
        memory: made.memory,
        view: vk::ImageView::null(),
    };
    match view(&memory.raw, handles.image, format) {
        Ok(view) => {
            handles.view = view;
            Ok(handles)
        }
        Err(error) => {
            destroy(&memory.raw, handles);
            Err(error)
        }
    }
}

/// Destroys a texture's objects, which are ours and which no frame draws with.
pub fn destroy(device: &ash::Device, handles: Handles) {
    // SAFETY: as said above; null ones are ignored.
    unsafe {
        device.destroy_image_view(handles.view, None);
        device.destroy_image(handles.image, None);
        device.free_memory(handles.memory, None);
    }
}

impl Driver for Allocator {
    fn make(&self, order: &Order) -> Option<Handles> {
        texture(self, order).ok()
    }

    fn free(&self, handles: Handles) {
        destroy(&self.raw, handles);
    }
}
