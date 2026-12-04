//! Images the host can scan out or sample: made in a format modifier it
//! takes, their memory exported as a dmabuf.

use std::os::fd::{FromRawFd, OwnedFd};

use ash::vk;
use layout::Size;

use super::device::Device;
use super::image::extent;
use super::pipeline::FORMAT;
use super::{Error, call};

/// What the host needs to know to take an image.
#[derive(Debug)]
pub struct Export {
    pub fd: OwnedFd,
    pub modifier: u64,
    /// Offset and stride of each memory plane within `fd`.
    pub planes: Vec<(u32, u32)>,
}

pub struct Made {
    pub image: vk::Image,
    pub memory: vk::DeviceMemory,
}

/// The modifiers the GPU can draw `FORMAT` in, with their plane counts.
pub fn modifiers(device: &Device) -> Vec<(u64, u32)> {
    of(device, FORMAT, vk::FormatFeatureFlags::COLOR_ATTACHMENT)
}

/// The modifiers the GPU can use `format` in as `wanted` says.
pub fn of(device: &Device, format: vk::Format, wanted: vk::FormatFeatureFlags) -> Vec<(u64, u32)> {
    let (instance, physical) = (device.instance(), device.physical);
    let mut list = vk::DrmFormatModifierPropertiesListEXT::default();
    let mut properties = vk::FormatProperties2::default().push_next(&mut list);
    // SAFETY: a live device; with a null array only the count is written.
    unsafe { instance.get_physical_device_format_properties2(physical, format, &mut properties) };
    let count = list.drm_format_modifier_count as usize;
    let mut found = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
    let mut list = vk::DrmFormatModifierPropertiesListEXT::default()
        .drm_format_modifier_properties(&mut found);
    let mut properties = vk::FormatProperties2::default().push_next(&mut list);
    // SAFETY: the array holds `count` entries.
    unsafe { instance.get_physical_device_format_properties2(physical, format, &mut properties) };
    found
        .iter()
        .filter(|m| m.drm_format_modifier_tiling_features.contains(wanted))
        .map(|m| (m.drm_format_modifier, m.drm_format_modifier_plane_count))
        .collect()
}

pub fn create(device: &Device, size: Size, modifiers: &[u64]) -> Result<Made, Error> {
    let dmabuf = vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
    let mut list =
        vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(modifiers);
    let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(dmabuf);
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(FORMAT)
        .extent(extent(size))
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
        .push_next(&mut list)
        .push_next(&mut external);
    // SAFETY: a live device with the extensions these structures belong to;
    // what is made is handed to the caller, or destroyed here on failure.
    unsafe {
        let image = call("vkCreateImage", device.raw.create_image(&info, None))?;
        let needs = device.raw.get_image_memory_requirements(image);
        let mut exported = vk::ExportMemoryAllocateInfo::default().handle_types(dmabuf);
        let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
        let allocate = vk::MemoryAllocateInfo::default()
            .push_next(&mut exported)
            .push_next(&mut dedicated);
        let memory = device
            .memory_type(
                needs,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
                vk::MemoryPropertyFlags::empty(),
            )
            .and_then(|index| device.allocate_with(needs, index, allocate));
        match memory {
            Ok(memory) => Ok(Made { image, memory }),
            Err(error) => {
                device.raw.destroy_image(image, None);
                Err(error)
            }
        }
    }
}

/// The dmabuf of a made image and how it is laid out in it.
pub fn describe(
    device: &Device,
    image: vk::Image,
    memory: vk::DeviceMemory,
) -> Result<Export, Error> {
    let instance = device.instance();
    let chosen = ash::ext::image_drm_format_modifier::Device::new(instance, &device.raw);
    let mut properties = vk::ImageDrmFormatModifierPropertiesEXT::default();
    // SAFETY: an image made with a modifier list on this device.
    call("vkGetImageDrmFormatModifierPropertiesEXT", unsafe {
        chosen.get_image_drm_format_modifier_properties(image, &mut properties)
    })?;
    let modifier = properties.drm_format_modifier;
    let count = modifiers(device)
        .into_iter()
        .find_map(|(m, planes)| (m == modifier).then_some(planes))
        .unwrap_or(1);
    let aspects = [
        vk::ImageAspectFlags::MEMORY_PLANE_0_EXT,
        vk::ImageAspectFlags::MEMORY_PLANE_1_EXT,
        vk::ImageAspectFlags::MEMORY_PLANE_2_EXT,
        vk::ImageAspectFlags::MEMORY_PLANE_3_EXT,
    ];
    let planes = aspects.into_iter().take(count as usize).map(|aspect| {
        let part = vk::ImageSubresource::default().aspect_mask(aspect);
        // SAFETY: a memory plane the image's modifier has.
        let layout = unsafe { device.raw.get_image_subresource_layout(image, part) };
        (layout.offset as u32, layout.row_pitch as u32)
    });
    let planes = planes.collect();
    let loader = ash::khr::external_memory_fd::Device::new(instance, &device.raw);
    let info = vk::MemoryGetFdInfoKHR::default()
        .memory(memory)
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    // SAFETY: exportable memory of this device.
    let raw = call("vkGetMemoryFdKHR", unsafe { loader.get_memory_fd(&info) })?;
    // SAFETY: a new descriptor that is ours.
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    Ok(Export {
        fd,
        modifier,
        planes,
    })
}
