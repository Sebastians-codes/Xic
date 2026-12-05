//! The blur pipeline: one triangle over the target, sampling one picture with
//! bilinear filtering, and the sets that name the pictures sampled.

use ash::vk;

use super::super::pipeline::{FORMAT, module};
use super::super::{Error, call};

const VERTEX: &[u8] = include_bytes!("../shaders/blur.vert.spv");
const FRAGMENT: &[u8] = include_bytes!("../shaders/blur.frag.spv");

/// The words of a pass's push constants.
pub const PASS: u32 = 52;
/// The most pictures sampled from at once: the scratch levels.
const SETS: u32 = 8;

pub struct BlurPipeline {
    device: ash::Device,
    sampler: vk::Sampler,
    set_layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    pub layout: vk::PipelineLayout,
    pub raw: vk::Pipeline,
}

impl Drop for BlurPipeline {
    fn drop(&mut self) {
        // SAFETY: our own objects (null ones are ignored); nothing is in
        // flight when the renderer drops us. The pool frees its sets.
        unsafe {
            self.device.destroy_pipeline(self.raw, None);
            self.device.destroy_pipeline_layout(self.layout, None);
            self.device.destroy_descriptor_pool(self.pool, None);
            self.device
                .destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_sampler(self.sampler, None);
        }
    }
}

impl BlurPipeline {
    pub fn new(device: &ash::Device, cache: vk::PipelineCache) -> Result<Self, Error> {
        let mut made = BlurPipeline {
            device: device.clone(),
            sampler: vk::Sampler::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            pool: vk::DescriptorPool::null(),
            layout: vk::PipelineLayout::null(),
            raw: vk::Pipeline::null(),
        };
        made.describe()?;
        let vertex = module(device, VERTEX)?;
        let fragment = module(device, FRAGMENT);
        let built = fragment.and_then(|fragment| {
            let built = build(device, made.layout, [vertex, fragment], cache);
            // SAFETY: the pipeline, if made, no longer needs its modules.
            unsafe { device.destroy_shader_module(fragment, None) };
            built
        });
        // SAFETY: as above.
        unsafe { device.destroy_shader_module(vertex, None) };
        made.raw = built?;
        Ok(made)
    }

    fn describe(&mut self) -> Result<(), Error> {
        let edge = vk::SamplerAddressMode::CLAMP_TO_EDGE;
        let sampler = vk::SamplerCreateInfo::default()
            .mag_filter(vk::Filter::LINEAR)
            .min_filter(vk::Filter::LINEAR)
            .address_mode_u(edge)
            .address_mode_v(edge);
        let binding = [vk::DescriptorSetLayoutBinding::default()
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        let layout = vk::DescriptorSetLayoutCreateInfo::default().bindings(&binding);
        let sizes = [vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: SETS,
        }];
        let pool = vk::DescriptorPoolCreateInfo::default()
            .max_sets(SETS)
            .pool_sizes(&sizes);
        let ranges = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            .size(PASS)];
        // SAFETY: a live device; the infos live across the calls, and what is
        // made is kept in `self`.
        unsafe {
            let device = &self.device;
            self.sampler = call("vkCreateSampler", device.create_sampler(&sampler, None))?;
            self.set_layout = call(
                "vkCreateDescriptorSetLayout",
                device.create_descriptor_set_layout(&layout, None),
            )?;
            self.pool = call(
                "vkCreateDescriptorPool",
                device.create_descriptor_pool(&pool, None),
            )?;
            let sets = [self.set_layout];
            let layout = vk::PipelineLayoutCreateInfo::default()
                .set_layouts(&sets)
                .push_constant_ranges(&ranges);
            self.layout = call(
                "vkCreatePipelineLayout",
                device.create_pipeline_layout(&layout, None),
            )?;
        }
        Ok(())
    }

    /// Sets naming `views` as the picture sampled, one each, in place of all
    /// made before. Nothing may be in flight.
    pub fn sets(&self, views: &[vk::ImageView]) -> Result<Vec<vk::DescriptorSet>, Error> {
        let layouts = vec![self.set_layout; views.len()];
        let wanted = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(self.pool)
            .set_layouts(&layouts);
        // SAFETY: our pool, with nothing using the sets it gives back; each
        // view lives as long as the sets that name it are used.
        unsafe {
            let reset = vk::DescriptorPoolResetFlags::empty();
            call(
                "vkResetDescriptorPool",
                self.device.reset_descriptor_pool(self.pool, reset),
            )?;
            let sets = call(
                "vkAllocateDescriptorSets",
                self.device.allocate_descriptor_sets(&wanted),
            )?;
            for (&set, &view) in sets.iter().zip(views) {
                let image = [vk::DescriptorImageInfo {
                    sampler: self.sampler,
                    image_view: view,
                    image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                }];
                let write = [vk::WriteDescriptorSet::default()
                    .dst_set(set)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(&image)];
                self.device.update_descriptor_sets(&write, &[]);
            }
            Ok(sets)
        }
    }
}

fn build(
    device: &ash::Device,
    layout: vk::PipelineLayout,
    [vertex, fragment]: [vk::ShaderModule; 2],
    cache: vk::PipelineCache,
) -> Result<vk::Pipeline, Error> {
    let stage = |kind, module| {
        vk::PipelineShaderStageCreateInfo::default()
            .stage(kind)
            .module(module)
            .name(c"main")
    };
    let stages = [
        stage(vk::ShaderStageFlags::VERTEX, vertex),
        stage(vk::ShaderStageFlags::FRAGMENT, fragment),
    ];
    let input = vk::PipelineVertexInputStateCreateInfo::default();
    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.0);
    let samples = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let blends = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blends);
    let changing = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&changing);
    let formats = [FORMAT];
    let mut rendering =
        vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
    let info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&input)
        .input_assembly_state(&assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&samples)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .push_next(&mut rendering);
    // SAFETY: a live device; `info` and all it points at live across the call.
    let made = unsafe { device.create_graphics_pipelines(cache, &[info], None) };
    let made = made.map_err(|(_, result)| Error::Call("vkCreateGraphicsPipelines", result))?;
    Ok(made[0])
}
