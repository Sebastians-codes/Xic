//! The one pipeline: instanced rectangles, of a colour or a client's texture,
//! blended premultiplied, drawn with dynamic rendering. Its shaders are compiled ahead (`scripts/shaders.sh`).

use ash::vk;

use super::instances::Instance;
use super::{Error, call};

const VERTEX: &[u8] = include_bytes!("shaders/rect.vert.spv");
const FRAGMENT: &[u8] = include_bytes!("shaders/rect.frag.spv");

/// What a frame is drawn in: the layout of `XRGB8888` in memory.
pub const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;

/// The words of a SPIR-V binary, which must be little-endian and whole.
pub(super) fn words(spirv: &[u8]) -> Vec<u32> {
    let (words, _) = spirv.as_chunks();
    words.iter().map(|&w| u32::from_le_bytes(w)).collect()
}

/// What both shaders are told of the target: its size and where on the
/// monitor it begins, four floats.
pub const SCREEN: u32 = 16;
pub const STAGES: vk::ShaderStageFlags = vk::ShaderStageFlags::from_raw(
    vk::ShaderStageFlags::VERTEX.as_raw() | vk::ShaderStageFlags::FRAGMENT.as_raw(),
);

pub struct Pipeline {
    device: ash::Device,
    pub layout: vk::PipelineLayout,
    pub raw: vk::Pipeline,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        // SAFETY: our own objects; the renderer drops this while the device
        // lives and nothing is in flight.
        unsafe {
            self.device.destroy_pipeline(self.raw, None);
            self.device.destroy_pipeline_layout(self.layout, None);
        }
    }
}

impl Pipeline {
    pub fn new(
        device: &ash::Device,
        textures: vk::DescriptorSetLayout,
        cache: vk::PipelineCache,
    ) -> Result<Self, Error> {
        let size = [vk::PushConstantRange::default()
            .stage_flags(STAGES)
            .size(SCREEN)];
        let sets = [textures];
        let info = vk::PipelineLayoutCreateInfo::default()
            .push_constant_ranges(&size)
            .set_layouts(&sets);
        // SAFETY: a live device; `info` lives across the call.
        let layout = unsafe { device.create_pipeline_layout(&info, None) };
        let mut pipeline = Pipeline {
            device: device.clone(),
            layout: call("vkCreatePipelineLayout", layout)?,
            raw: vk::Pipeline::null(),
        };
        let vertex = module(device, VERTEX)?;
        let fragment = module(device, FRAGMENT);
        let built = fragment.and_then(|fragment| {
            let built = build(device, pipeline.layout, [vertex, fragment], cache);
            // SAFETY: the pipeline, if made, no longer needs its modules.
            unsafe { device.destroy_shader_module(fragment, None) };
            built
        });
        // SAFETY: as above.
        unsafe { device.destroy_shader_module(vertex, None) };
        pipeline.raw = built?;
        Ok(pipeline)
    }
}

pub(super) fn module(device: &ash::Device, spirv: &[u8]) -> Result<vk::ShaderModule, Error> {
    let code = words(spirv);
    let info = vk::ShaderModuleCreateInfo::default().code(&code);
    // SAFETY: valid SPIR-V that we compiled and committed.
    call("vkCreateShaderModule", unsafe {
        device.create_shader_module(&info, None)
    })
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
    let bindings = [vk::VertexInputBindingDescription::default()
        .stride(size_of::<Instance>() as u32)
        .input_rate(vk::VertexInputRate::INSTANCE)];
    let attribute = |location, format, offset| {
        vk::VertexInputAttributeDescription::default()
            .location(location)
            .format(format)
            .offset(offset)
    };
    let attributes = [
        attribute(0, vk::Format::R32G32B32A32_SINT, 0),
        attribute(1, vk::Format::R8G8B8A8_UNORM, 16),
        attribute(2, vk::Format::R32G32_UINT, 20),
        attribute(3, vk::Format::R32_UINT, 36),
        attribute(4, vk::Format::R32_UINT, 40),
        attribute(5, vk::Format::R32G32_UINT, 28),
        attribute(6, vk::Format::R32G32B32A32_SINT, 44),
        attribute(7, vk::Format::R32_UINT, 60),
    ];
    let input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&bindings)
        .vertex_attribute_descriptions(&attributes);
    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.0);
    let samples = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let blends = [blending()];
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

/// Premultiplied source over destination. What is opaque stays so; a window
/// drawn on nothing keeps its corners clear.
fn blending() -> vk::PipelineColorBlendAttachmentState {
    vk::PipelineColorBlendAttachmentState::default()
        .blend_enable(true)
        .src_color_blend_factor(vk::BlendFactor::ONE)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_write_mask(vk::ColorComponentFlags::RGBA)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_shaders_are_whole_spirv() {
        for spirv in [VERTEX, FRAGMENT] {
            assert_eq!(spirv.len() % 4, 0);
            assert_eq!(words(spirv).first(), Some(&0x0723_0203), "magic number");
        }
    }
}
