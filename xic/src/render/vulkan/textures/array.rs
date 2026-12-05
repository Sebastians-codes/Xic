//! The array of textures the shader reads: made once, its places filled as
//! images come, ours and those lent to us.

use ash::vk;

use super::super::cache::SLOTS;
use super::super::{Error, call};
use super::Textures;

impl Textures {
    /// The array the shader reads: places may be empty, and may be filled
    /// while recorded commands refer to the set.
    pub(super) fn describe(&mut self) -> Result<(), Error> {
        let flags = [vk::DescriptorBindingFlags::PARTIALLY_BOUND
            | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND];
        let mut binding_flags =
            vk::DescriptorSetLayoutBindingFlagsCreateInfo::default().binding_flags(&flags);
        let bindings = [vk::DescriptorSetLayoutBinding::default()
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(SLOTS)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let layout = vk::DescriptorSetLayoutCreateInfo::default()
            .bindings(&bindings)
            .flags(vk::DescriptorSetLayoutCreateFlags::UPDATE_AFTER_BIND_POOL)
            .push_next(&mut binding_flags);
        let sizes = [vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: SLOTS,
        }];
        let pool = vk::DescriptorPoolCreateInfo::default()
            .max_sets(1)
            .pool_sizes(&sizes)
            .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND);
        let sampler = vk::SamplerCreateInfo::default();
        // SAFETY: a live device; the infos live across the calls, and what is
        // made is kept in `self`.
        unsafe {
            let device = &self.device;
            self.sampler = call("vkCreateSampler", device.create_sampler(&sampler, None))?;
            self.layout = call(
                "vkCreateDescriptorSetLayout",
                device.create_descriptor_set_layout(&layout, None),
            )?;
            self.pool = call(
                "vkCreateDescriptorPool",
                device.create_descriptor_pool(&pool, None),
            )?;
            let layouts = [self.layout];
            let sets = vk::DescriptorSetAllocateInfo::default()
                .descriptor_pool(self.pool)
                .set_layouts(&layouts);
            self.set = call(
                "vkAllocateDescriptorSets",
                device.allocate_descriptor_sets(&sets),
            )?[0];
        }
        Ok(())
    }

    /// Puts a picture of someone else's, which stays theirs, in a place of
    /// the shader's array. No frame may be in flight.
    pub fn lend(&self, slot: u32, view: vk::ImageView) {
        self.point(slot, view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
    }

    pub(super) fn point(&self, slot: u32, view: vk::ImageView, layout: vk::ImageLayout) {
        let images = [vk::DescriptorImageInfo {
            sampler: self.sampler,
            image_view: view,
            image_layout: layout,
        }];
        let write = [vk::WriteDescriptorSet::default()
            .dst_set(self.set)
            .dst_array_element(slot)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&images)];
        // SAFETY: a set made for updating while commands refer to it, and a
        // view its owner keeps until the place is pointed elsewhere or the
        // frames drawing it are done.
        unsafe { self.device.update_descriptor_sets(&write, &[]) };
    }
}
