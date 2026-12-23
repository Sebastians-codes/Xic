//! The device's memory: which type suits, and allocating it. A copy of its
//! own goes to the thread that imports dmabufs.

use ash::vk;

use super::{Error, call, select};

#[derive(Clone)]
pub struct Allocator {
    pub raw: ash::Device,
    /// Tells of a dmabuf's memory.
    pub dmabufs: ash::khr::external_memory_fd::Device,
    /// The property bits of each memory type.
    types: Vec<u32>,
}

impl Allocator {
    pub fn new(
        instance: &ash::Instance,
        raw: &ash::Device,
        memory: &vk::PhysicalDeviceMemoryProperties,
    ) -> Self {
        let types = &memory.memory_types[..memory.memory_type_count as usize];
        Allocator {
            raw: raw.clone(),
            dmabufs: ash::khr::external_memory_fd::Device::new(instance, raw),
            types: types.iter().map(|t| t.property_flags.as_raw()).collect(),
        }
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
            &self.types,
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
