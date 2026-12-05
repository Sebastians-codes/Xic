//! The instance, the chosen physical device and a device with one graphics
//! queue, at high priority where the driver lets us.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ash::vk;

use super::gbm::Gbm;
use super::loader::{LIBRARY, Loader};
use super::select::{self, Gpu, PriorityExtension};
use super::store;
use super::validation::{self, Messenger};
use super::{Error, call};
use crate::backend::drm_node::DrmNode;

struct Instance {
    /// Only where validation was asked for.
    messenger: Option<Messenger>,
    raw: ash::Instance,
    // Dropped after `raw` is destroyed: the functions live in it.
    _loader: Loader,
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.messenger = None;
        // SAFETY: made by us; everything made from it is gone, because its
        // owners hold or are dropped before this.
        unsafe { self.raw.destroy_instance(None) };
    }
}

impl Instance {
    fn new() -> Result<Self, Error> {
        let loader = Loader::open(LIBRARY)?;
        let application = vk::ApplicationInfo::default()
            .application_name(c"xic")
            .api_version(select::NEEDED_API);
        let asked = validation::asked();
        let extensions = [ash::ext::debug_utils::NAME.as_ptr()];
        let layers = [validation::LAYER.as_ptr()];
        // Heard while the instance is made and destroyed, too.
        let mut reports = validation::wanted();
        let mut info = vk::InstanceCreateInfo::default().application_info(&application);
        if asked {
            info = info
                .enabled_extension_names(&extensions)
                .push_next(&mut reports);
            if validation::installed(&loader)? {
                info = info.enabled_layer_names(&layers);
            }
        }
        // SAFETY: `info` and what it points at live across the call.
        let raw = unsafe { loader.entry.create_instance(&info, None) };
        let raw = call("vkCreateInstance", raw)?;
        let mut instance = Instance {
            messenger: None,
            raw,
            _loader: loader,
        };
        if asked {
            let messenger = Messenger::new(&instance._loader, &instance.raw)?;
            instance.messenger = Some(messenger);
        }
        Ok(instance)
    }

    /// What host memory imported into `device` must be aligned to.
    fn host_alignment(&self, device: vk::PhysicalDevice) -> u64 {
        let mut host = vk::PhysicalDeviceExternalMemoryHostPropertiesEXT::default();
        let mut properties = vk::PhysicalDeviceProperties2::default().push_next(&mut host);
        // SAFETY: a physical device of this instance that has the extension.
        unsafe {
            self.raw
                .get_physical_device_properties2(device, &mut properties)
        };
        host.min_imported_host_pointer_alignment
    }

    /// Every physical device and what matters about it.
    fn gpus(&self) -> Result<Vec<(vk::PhysicalDevice, Gpu)>, Error> {
        // SAFETY: a live instance.
        let devices = unsafe { self.raw.enumerate_physical_devices() };
        let devices = call("vkEnumeratePhysicalDevices", devices)?;
        devices
            .into_iter()
            .map(|device| Ok((device, self.describe(device)?)))
            .collect()
    }

    fn describe(&self, device: vk::PhysicalDevice) -> Result<Gpu, Error> {
        // SAFETY: `device` belongs to this instance, here and below.
        let extensions = unsafe { self.raw.enumerate_device_extension_properties(device) };
        let extensions = call("vkEnumerateDeviceExtensionProperties", extensions)?;
        let has = |wanted: &std::ffi::CStr| {
            extensions
                .iter()
                .any(|e| e.extension_name_as_c_str() == Ok(wanted))
        };
        let mut drm = vk::PhysicalDeviceDrmPropertiesEXT::default();
        let mut properties = vk::PhysicalDeviceProperties2::default();
        let nodes = has(ash::ext::physical_device_drm::NAME);
        if nodes {
            properties = properties.push_next(&mut drm);
        }
        // SAFETY: the chain holds only structures this device knows.
        unsafe {
            self.raw
                .get_physical_device_properties2(device, &mut properties)
        };
        let main = properties.properties;
        let name = main.device_name_as_c_str().unwrap_or(c"unnamed");
        let name = name.to_string_lossy().into_owned();
        let node = |has: vk::Bool32, major: i64, minor: i64| {
            (nodes && has != 0).then_some(DrmNode {
                major: major.cast_unsigned(),
                minor: minor.cast_unsigned(),
            })
        };
        // SAFETY: as above.
        let families = unsafe { self.raw.get_physical_device_queue_family_properties(device) };
        let family = families.iter().position(|f| {
            f.queue_flags.contains(vk::QueueFlags::GRAPHICS) && f.timestamp_valid_bits > 0
        });
        let priority_extension = if has(ash::khr::global_priority::NAME) {
            Some(PriorityExtension::Khr)
        } else {
            has(ash::ext::global_priority::NAME).then_some(PriorityExtension::Ext)
        };
        let export = EXPORT.iter().all(|&extension| has(extension));
        let host = has(ash::ext::external_memory_host::NAME);
        Ok(Gpu {
            host,
            export,
            name,
            vendor: main.vendor_id,
            api: main.api_version,
            family: family.map(|f| f as u32),
            priority_extension,
            primary: node(drm.has_primary, drm.primary_major, drm.primary_minor),
            render: node(drm.has_render, drm.render_major, drm.render_minor),
        })
    }
}

/// What sharing drawn images as dmabufs takes.
const EXPORT: [&std::ffi::CStr; 5] = [
    ash::khr::external_memory_fd::NAME,
    ash::khr::external_semaphore_fd::NAME,
    ash::ext::external_memory_dma_buf::NAME,
    ash::ext::image_drm_format_modifier::NAME,
    ash::ext::queue_family_foreign::NAME,
];

/// What the driver reports about this machine's GPUs.
pub fn gpus() -> Result<Vec<Gpu>, Error> {
    let instance = Instance::new()?;
    Ok(instance.gpus()?.into_iter().map(|(_, gpu)| gpu).collect())
}

pub struct Device {
    pub raw: ash::Device,
    pub queue: vk::Queue,
    pub family: u32,
    pub gpu: Gpu,
    /// The queue runs at high global priority.
    pub high_priority: bool,
    /// Nanoseconds per timestamp tick, and the bits the counter keeps.
    pub tick: f32,
    pub time_bits: u32,
    /// The property bits of each memory type.
    memory: Vec<u32>,
    pub physical: vk::PhysicalDevice,
    /// What imported host memory must be aligned to; 0 when none can be.
    pub host_alignment: u64,
    /// The widest or highest 2D image it makes.
    pub largest_side: i32,
    /// The allocator of buffers a display scans out, once one was asked for
    /// (`gbm`).
    pub buffers: OnceCell<Rc<Gbm>>,
    // Last: destroyed after the device.
    instance: Instance,
}

impl Device {
    /// The device owning `wanted`, or the only usable one.
    pub fn open(wanted: Option<DrmNode>) -> Result<Self, Error> {
        let instance = Instance::new()?;
        let found = instance.gpus()?;
        let described: Vec<Gpu> = found.iter().map(|(_, gpu)| gpu.clone()).collect();
        let index = select::choose(&described, wanted).map_err(Error::NoDevice)?;
        let (physical, gpu) = found[index].clone();
        let family = gpu.family.unwrap_or(0);
        let (raw, high_priority) = create(&instance.raw, physical, family, &gpu)?;
        let imports_host = gpu.host;
        // SAFETY: a live instance and its device; family 0 queue 0 was asked
        // for when the device was made.
        let (queue, limits, families, memory) = unsafe {
            (
                raw.get_device_queue(family, 0),
                instance.raw.get_physical_device_properties(physical).limits,
                instance
                    .raw
                    .get_physical_device_queue_family_properties(physical),
                instance.raw.get_physical_device_memory_properties(physical),
            )
        };
        let types = &memory.memory_types[..memory.memory_type_count as usize];
        Ok(Device {
            raw,
            queue,
            family,
            gpu,
            high_priority,
            largest_side: i32::try_from(limits.max_image_dimension2_d).unwrap_or(i32::MAX),
            tick: limits.timestamp_period,
            time_bits: families
                .get(family as usize)
                .map_or(0, |f| f.timestamp_valid_bits),
            memory: types.iter().map(|t| t.property_flags.as_raw()).collect(),
            host_alignment: if imports_host {
                instance.host_alignment(physical)
            } else {
                0
            },
            physical,
            buffers: OnceCell::new(),
            instance,
        })
    }

    pub fn instance(&self) -> &ash::Instance {
        &self.instance.raw
    }

    /// Memory for `needs`, with the wanted properties.
    pub fn allocate(
        &self,
        needs: vk::MemoryRequirements,
        wanted: vk::MemoryPropertyFlags,
        preferred: vk::MemoryPropertyFlags,
    ) -> Result<vk::DeviceMemory, Error> {
        let index = self.memory_type(needs, wanted, preferred)?;
        self.allocate_with(needs, index, vk::MemoryAllocateInfo::default())
    }

    /// The memory type for `needs` with the wanted properties.
    pub fn memory_type(
        &self,
        needs: vk::MemoryRequirements,
        wanted: vk::MemoryPropertyFlags,
        preferred: vk::MemoryPropertyFlags,
    ) -> Result<u32, Error> {
        let found = select::memory_type(
            &self.memory,
            needs.memory_type_bits,
            wanted.as_raw(),
            preferred.as_raw(),
        );
        found.ok_or(Error::Call(
            "choosing memory",
            vk::Result::ERROR_OUT_OF_DEVICE_MEMORY,
        ))
    }

    /// Allocates for `needs` from type `index`, with whatever `info` chains.
    pub fn allocate_with(
        &self,
        needs: vk::MemoryRequirements,
        index: u32,
        info: vk::MemoryAllocateInfo<'_>,
    ) -> Result<vk::DeviceMemory, Error> {
        let info = info.allocation_size(needs.size).memory_type_index(index);
        // SAFETY: a live device and a type it reported.
        call("vkAllocateMemory", unsafe {
            self.raw.allocate_memory(&info, None)
        })
    }
}

impl Device {
    /// The file in `dir` for what this GPU's driver compiles.
    pub fn cache_file(&self, dir: &Path) -> PathBuf {
        // SAFETY: a live instance and a physical device of it.
        let found = unsafe {
            self.instance
                .raw
                .get_physical_device_properties(self.physical)
        };
        let ids = [found.vendor_id, found.device_id, found.driver_version];
        store::file(dir, ids, &found.pipeline_cache_uuid)
    }

    /// Waits until the GPU runs nothing of ours, however long its driver
    /// takes to say so.
    pub fn wait_idle(&self) {
        // SAFETY: a live device, used from this thread only. Nothing useful
        // to do if it fails: the device is lost, and runs nothing.
        unsafe {
            let _ = self.raw.device_wait_idle();
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // Nothing of it may still be running.
        self.wait_idle();
        // SAFETY: everything made from the device is dropped before it.
        unsafe { self.raw.destroy_device(None) };
    }
}

/// Makes the device, asking for high priority first and for less if refused.
fn create(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    family: u32,
    gpu: &Gpu,
) -> Result<(ash::Device, bool), Error> {
    let extension = gpu.priority_extension;
    let mut refused = vk::Result::ERROR_INITIALIZATION_FAILED;
    for &attempt in select::priority_attempts(extension) {
        let mut high = vk::DeviceQueueGlobalPriorityCreateInfoKHR::default()
            .global_priority(vk::QueueGlobalPriorityKHR::HIGH);
        let priorities = [1.0];
        let mut queue = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&priorities);
        let name = attempt.map(|extension| match extension {
            PriorityExtension::Khr => ash::khr::global_priority::NAME.as_ptr(),
            PriorityExtension::Ext => ash::ext::global_priority::NAME.as_ptr(),
        });
        if attempt.is_some() {
            queue = queue.push_next(&mut high);
        }
        let queues = [queue];
        let mut names = [std::ptr::null(); EXPORT.len() + 2];
        let exported = gpu.export.then_some(EXPORT).into_iter().flatten();
        let mut count = 0;
        let host = gpu
            .host
            .then_some(ash::ext::external_memory_host::NAME.as_ptr());
        for wanted in exported.map(|e| e.as_ptr()).chain(host).chain(name) {
            names[count] = wanted;
            count += 1;
        }
        let mut rendering = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true);
        // One array of textures for the one recorded draw, filled while the
        // commands exist.
        let mut indexing = vk::PhysicalDeviceVulkan12Features::default()
            .descriptor_binding_partially_bound(true)
            .descriptor_binding_sampled_image_update_after_bind(true)
            .shader_sampled_image_array_non_uniform_indexing(true);
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&names[..count])
            .push_next(&mut rendering)
            .push_next(&mut indexing);
        // SAFETY: `info` and everything it points at live across the call.
        match unsafe { instance.create_device(physical, &info, None) } {
            Ok(device) => return Ok((device, attempt.is_some())),
            Err(result) if attempt.is_some() && select::refused_priority(result) => {
                refused = result;
            }
            Err(result) => return Err(Error::Call("vkCreateDevice", result)),
        }
    }
    Err(Error::Call("vkCreateDevice", refused))
}
