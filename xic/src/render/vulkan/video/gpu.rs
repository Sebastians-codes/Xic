//! The device clips are encoded with, its two queues, and what is made on it:
//! all of that is destroyed with it, last made first.

use std::cell::RefCell;
use std::ffi::CStr;

use ash::{khr, vk};

use super::super::allocator::Allocator;
use super::super::device::Instance;
use super::super::select::{self, Gpu as Described};
use super::super::{Error, call, import};
use crate::backend::drm_node::DrmNode;

const EXTENSIONS: [&CStr; 7] = [
    khr::video_queue::NAME,
    khr::video_encode_queue::NAME,
    khr::video_encode_h264::NAME,
    khr::external_memory_fd::NAME,
    ash::ext::external_memory_dma_buf::NAME,
    ash::ext::image_drm_format_modifier::NAME,
    ash::ext::queue_family_foreign::NAME,
];

/// A queue and its family.
#[derive(Clone, Copy)]
pub struct Queue {
    pub raw: vk::Queue,
    pub family: u32,
}

enum Object {
    Memory(vk::DeviceMemory),
    Buffer(vk::Buffer),
    Image(vk::Image),
    View(vk::ImageView),
    Commands(vk::CommandPool),
    Fence(vk::Fence),
    Semaphore(vk::Semaphore),
    Queries(vk::QueryPool),
    Sampler(vk::Sampler),
    SetLayout(vk::DescriptorSetLayout),
    Sets(vk::DescriptorPool),
    Layout(vk::PipelineLayout),
    Pipeline(vk::Pipeline),
    Session(vk::VideoSessionKHR),
    Parameters(vk::VideoSessionParametersKHR),
}

pub struct Gpu {
    pub raw: ash::Device,
    pub memory: Allocator,
    pub video: khr::video_queue::Device,
    pub encoder: khr::video_encode_queue::Device,
    pub asked: khr::video_queue::Instance,
    pub physical: vk::PhysicalDevice,
    pub shading: Queue,
    pub encoding: Queue,
    made: RefCell<Vec<Object>>,
    // Last: destroyed after the device.
    instance: Instance,
}

/// The family with all of `wanted` and none of `without`.
fn family(
    all: &[vk::QueueFamilyProperties],
    wanted: vk::QueueFlags,
    without: vk::QueueFlags,
) -> Option<u32> {
    let fits = |f: &vk::QueueFamilyProperties| {
        f.queue_flags.contains(wanted) && !f.queue_flags.intersects(without)
    };
    all.iter().position(fits).map(|i| i as u32)
}

impl Gpu {
    /// The device xic draws with, `wanted`, or the only one.
    pub fn open(wanted: Option<DrmNode>) -> Result<Self, Error> {
        let instance = Instance::new()?;
        let found = instance.gpus()?;
        let described: Vec<Described> = found.iter().map(|(_, gpu)| gpu.clone()).collect();
        let index = select::choose(&described, wanted).map_err(Error::NoDevice)?;
        let physical = found[index].0;
        if !instance.has_all(physical, &EXTENSIONS)? {
            return Err(Error::NoEncoder("this GPU's driver encodes no H.264"));
        }
        // SAFETY: a live instance and a device of it, here and below.
        let families = unsafe {
            instance
                .raw
                .get_physical_device_queue_family_properties(physical)
        };
        let (none, graphics) = (vk::QueueFlags::empty(), vk::QueueFlags::GRAPHICS);
        // Beside the game's own work rather than in its queue, if there is one.
        let shading = family(&families, vk::QueueFlags::COMPUTE, graphics);
        let shading = shading.or_else(|| family(&families, vk::QueueFlags::COMPUTE, none));
        let encoding = family(&families, vk::QueueFlags::VIDEO_ENCODE_KHR, none);
        let (Some(shading), Some(encoding)) = (shading, encoding) else {
            return Err(Error::NoEncoder("this GPU has no queue that encodes"));
        };
        let priorities = [1.0];
        let queues = [shading, encoding].map(|family| {
            vk::DeviceQueueCreateInfo::default()
                .queue_family_index(family)
                .queue_priorities(&priorities)
        });
        let names = EXTENSIONS.map(CStr::as_ptr);
        let mut modern = vk::PhysicalDeviceVulkan13Features::default().synchronization2(true);
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&names)
            .push_next(&mut modern);
        // SAFETY: `info` and what it points at live across the call.
        let raw = unsafe { instance.raw.create_device(physical, &info, None) };
        let raw = call("vkCreateDevice", raw)?;
        // SAFETY: queue 0 of both families was asked for just now.
        let queue = |family| Queue {
            raw: unsafe { raw.get_device_queue(family, 0) },
            family,
        };
        // SAFETY: as the families above.
        let memory = unsafe { instance.raw.get_physical_device_memory_properties(physical) };
        Ok(Gpu {
            memory: Allocator::new(&instance.raw, &raw, &memory),
            video: khr::video_queue::Device::new(&instance.raw, &raw),
            encoder: khr::video_encode_queue::Device::new(&instance.raw, &raw),
            asked: khr::video_queue::Instance::new(instance.entry(), &instance.raw),
            physical,
            shading: queue(shading),
            encoding: queue(encoding),
            made: RefCell::default(),
            raw,
            instance,
        })
    }

    pub fn instance(&self) -> &ash::Instance {
        &self.instance.raw
    }

    fn keep(&self, object: Object) {
        self.made.borrow_mut().push(object);
    }

    /// Memory for `needs`, destroyed with the device.
    pub fn allocate(
        &self,
        needs: vk::MemoryRequirements,
        wanted: vk::MemoryPropertyFlags,
    ) -> Result<vk::DeviceMemory, Error> {
        let memory = self.memory.allocate(needs, wanted, wanted)?;
        self.keep(Object::Memory(memory));
        Ok(memory)
    }

    pub fn buffer(
        &self,
        info: &vk::BufferCreateInfo<'_>,
        wanted: vk::MemoryPropertyFlags,
    ) -> Result<(vk::Buffer, vk::DeviceMemory), Error> {
        // SAFETY: a live device; `info` lives across the call.
        let raw = call("vkCreateBuffer", unsafe {
            self.raw.create_buffer(info, None)
        })?;
        self.keep(Object::Buffer(raw));
        // SAFETY: the buffer just made.
        let needs = unsafe { self.raw.get_buffer_memory_requirements(raw) };
        let memory = self.allocate(needs, wanted)?;
        // SAFETY: memory allocated for this buffer, bound once.
        call("vkBindBufferMemory", unsafe {
            self.raw.bind_buffer_memory(raw, memory, 0)
        })?;
        Ok((raw, memory))
    }

    pub fn image(&self, info: &vk::ImageCreateInfo<'_>) -> Result<vk::Image, Error> {
        // SAFETY: a live device; `info` lives across the call.
        let raw = call("vkCreateImage", unsafe {
            self.raw.create_image(info, None)
        })?;
        self.keep(Object::Image(raw));
        // SAFETY: the image just made.
        let needs = unsafe { self.raw.get_image_memory_requirements(raw) };
        let memory = self.allocate(needs, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
        // SAFETY: memory allocated for this image, bound once.
        call("vkBindImageMemory", unsafe {
            self.raw.bind_image_memory(raw, memory, 0)
        })?;
        Ok(raw)
    }

    pub fn view(
        &self,
        image: vk::Image,
        format: vk::Format,
        layer: u32,
    ) -> Result<vk::ImageView, Error> {
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(whole(layer, 1));
        // SAFETY: a live device and a bound image of it.
        let view = call("vkCreateImageView", unsafe {
            self.raw.create_image_view(&info, None)
        })?;
        self.keep(Object::View(view));
        Ok(view)
    }

    /// Takes over an imported dmabuf's image.
    pub fn adopt(&self, imported: import::Imported) -> vk::Image {
        self.keep(Object::Memory(imported.memory));
        self.keep(Object::Image(imported.image));
        imported.image
    }

    /// A command buffer for `queue`, recorded anew each time.
    pub fn commands(&self, queue: Queue) -> Result<vk::CommandBuffer, Error> {
        let info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(queue.family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        // SAFETY: a live device and a family it was made with.
        let pool = call("vkCreateCommandPool", unsafe {
            self.raw.create_command_pool(&info, None)
        })?;
        self.keep(Object::Commands(pool));
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .command_buffer_count(1);
        // SAFETY: the pool just made.
        let made = call("vkAllocateCommandBuffers", unsafe {
            self.raw.allocate_command_buffers(&info)
        })?;
        made.first().copied().ok_or(Error::NoFrame)
    }

    pub fn fence(&self) -> Result<vk::Fence, Error> {
        // SAFETY: a live device, here and in the makers below.
        let fence = unsafe { self.raw.create_fence(&vk::FenceCreateInfo::default(), None) };
        let fence = call("vkCreateFence", fence)?;
        self.keep(Object::Fence(fence));
        Ok(fence)
    }

    pub fn semaphore(&self) -> Result<vk::Semaphore, Error> {
        let info = vk::SemaphoreCreateInfo::default();
        // SAFETY: as above.
        let made = unsafe { self.raw.create_semaphore(&info, None) };
        let made = call("vkCreateSemaphore", made)?;
        self.keep(Object::Semaphore(made));
        Ok(made)
    }

    pub fn queries(&self, info: &vk::QueryPoolCreateInfo<'_>) -> Result<vk::QueryPool, Error> {
        // SAFETY: as above; what `info` chains lives across the call.
        let made = unsafe { self.raw.create_query_pool(info, None) };
        let made = call("vkCreateQueryPool", made)?;
        self.keep(Object::Queries(made));
        Ok(made)
    }

    pub fn keep_sampler(&self, sampler: vk::Sampler) {
        self.keep(Object::Sampler(sampler));
    }

    pub fn keep_set_layout(&self, layout: vk::DescriptorSetLayout) {
        self.keep(Object::SetLayout(layout));
    }

    pub fn keep_sets(&self, pool: vk::DescriptorPool) {
        self.keep(Object::Sets(pool));
    }

    pub fn keep_layout(&self, layout: vk::PipelineLayout) {
        self.keep(Object::Layout(layout));
    }

    pub fn keep_pipeline(&self, pipeline: vk::Pipeline) {
        self.keep(Object::Pipeline(pipeline));
    }

    pub fn keep_session(&self, session: vk::VideoSessionKHR) {
        self.keep(Object::Session(session));
    }

    pub fn keep_parameters(&self, parameters: vk::VideoSessionParametersKHR) {
        self.keep(Object::Parameters(parameters));
    }

    /// SAFETY: `object` is ours, not in use, and destroyed this once.
    unsafe fn destroy(&self, object: &Object) {
        let (vk, video) = (&self.raw, self.video.fp());
        // SAFETY: the caller's word.
        unsafe {
            match *object {
                Object::Memory(o) => vk.free_memory(o, None),
                Object::Buffer(o) => vk.destroy_buffer(o, None),
                Object::Image(o) => vk.destroy_image(o, None),
                Object::View(o) => vk.destroy_image_view(o, None),
                Object::Commands(o) => vk.destroy_command_pool(o, None),
                Object::Fence(o) => vk.destroy_fence(o, None),
                Object::Semaphore(o) => vk.destroy_semaphore(o, None),
                Object::Queries(o) => vk.destroy_query_pool(o, None),
                Object::Sampler(o) => vk.destroy_sampler(o, None),
                Object::SetLayout(o) => vk.destroy_descriptor_set_layout(o, None),
                Object::Sets(o) => vk.destroy_descriptor_pool(o, None),
                Object::Layout(o) => vk.destroy_pipeline_layout(o, None),
                Object::Pipeline(o) => vk.destroy_pipeline(o, None),
                Object::Session(o) => {
                    (video.destroy_video_session_khr)(vk.handle(), o, std::ptr::null());
                }
                Object::Parameters(o) => {
                    (video.destroy_video_session_parameters_khr)(vk.handle(), o, std::ptr::null());
                }
            }
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        let made = std::mem::take(&mut *self.made.borrow_mut());
        // SAFETY: the device is idle once waited for, everything made on it
        // is in `made` once, and nothing outlives this.
        unsafe {
            let _ = self.raw.device_wait_idle();
            // An image's memory was kept after it: freeing it first is allowed
            // as nothing uses the image any more.
            for object in made.iter().rev() {
                self.destroy(object);
            }
            self.raw.destroy_device(None);
        }
    }
}

/// `count` layers of a picture from `layer` on.
pub fn whole(layer: u32, count: u32) -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .base_array_layer(layer)
        .layer_count(count)
}
