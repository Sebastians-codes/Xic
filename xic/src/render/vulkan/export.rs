//! Images shared as dmabufs: what the other side needs to know of one, and
//! which format modifiers the GPU takes. They are made in `scanout`.

use std::os::fd::OwnedFd;

use ash::vk;

use super::device::Device;
use super::pipeline::FORMAT;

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
    on(device.instance(), device.physical, format, wanted)
}

/// The same of a GPU no renderer is on.
pub fn on(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    format: vk::Format,
    wanted: vk::FormatFeatureFlags,
) -> Vec<(u64, u32)> {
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
