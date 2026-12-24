//! The shader that turns xic's picture into the encoder's colours: the
//! picture is a dmabuf xic draws into, what comes out a buffer.

use ash::vk;

use super::super::ahead::Order;
use super::super::pipeline::words;
use super::super::{Error, call, import};
use super::gpu::{Gpu, whole};
use super::group::Frame;

const SHADER: &[u8] = include_bytes!("../shaders/nv12.comp.spv");
const STAGE: vk::ShaderStageFlags = vk::ShaderStageFlags::COMPUTE;
const SAMPLED: vk::DescriptorType = vk::DescriptorType::COMBINED_IMAGE_SAMPLER;
const STORAGE: vk::DescriptorType = vk::DescriptorType::STORAGE_BUFFER;
/// What one group of the shader makes, in pixels.
const TILE: (u32, u32) = (32, 16);

pub struct Shading {
    picture: vk::Image,
    /// The colours, for the encoder's queue to copy in.
    pub nv12: vk::Buffer,
    frame: Frame,
    commands: vk::CommandBuffer,
    layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    set: vk::DescriptorSet,
}

fn set_layout(gpu: &Gpu) -> Result<vk::DescriptorSetLayout, Error> {
    let vk = &gpu.raw;
    // SAFETY: a live device; everything pointed at lives across the calls,
    // here and in all of this file.
    let sampler = unsafe { vk.create_sampler(&vk::SamplerCreateInfo::default(), None) };
    let sampler = [call("vkCreateSampler", sampler)?];
    gpu.keep_sampler(sampler[0]);
    let binding = |at, kind| {
        vk::DescriptorSetLayoutBinding::default()
            .binding(at)
            .descriptor_type(kind)
            .descriptor_count(1)
            .stage_flags(STAGE)
    };
    let bindings = [
        binding(0, SAMPLED).immutable_samplers(&sampler),
        binding(1, STORAGE),
    ];
    let info = vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings);
    // SAFETY: as above.
    let made = unsafe { vk.create_descriptor_set_layout(&info, None) };
    let made = call("vkCreateDescriptorSetLayout", made)?;
    gpu.keep_set_layout(made);
    Ok(made)
}

/// The set that names `view` and `nv12` to the shader.
fn describe(
    gpu: &Gpu,
    layout: vk::DescriptorSetLayout,
    view: vk::ImageView,
    nv12: vk::Buffer,
) -> Result<vk::DescriptorSet, Error> {
    let vk = &gpu.raw;
    let one = |kind| {
        vk::DescriptorPoolSize::default()
            .ty(kind)
            .descriptor_count(1)
    };
    let sizes = [one(SAMPLED), one(STORAGE)];
    let info = vk::DescriptorPoolCreateInfo::default()
        .max_sets(1)
        .pool_sizes(&sizes);
    // SAFETY: as in `set_layout`.
    let pool = unsafe { vk.create_descriptor_pool(&info, None) };
    let pool = call("vkCreateDescriptorPool", pool)?;
    gpu.keep_sets(pool);
    let layouts = [layout];
    let info = vk::DescriptorSetAllocateInfo::default()
        .descriptor_pool(pool)
        .set_layouts(&layouts);
    // SAFETY: the pool just made, with room for it.
    let sets = unsafe { vk.allocate_descriptor_sets(&info) };
    let set = *call("vkAllocateDescriptorSets", sets)?
        .first()
        .ok_or(Error::NoFrame)?;
    let image = [vk::DescriptorImageInfo::default()
        .image_view(view)
        .image_layout(vk::ImageLayout::GENERAL)];
    let buffer = [vk::DescriptorBufferInfo::default()
        .buffer(nv12)
        .range(vk::WHOLE_SIZE)];
    let write = vk::WriteDescriptorSet::default().dst_set(set);
    let writes = [
        write.descriptor_type(SAMPLED).image_info(&image),
        write
            .dst_binding(1)
            .descriptor_type(STORAGE)
            .buffer_info(&buffer),
    ];
    // SAFETY: a set no commands use yet.
    unsafe { vk.update_descriptor_sets(&writes, &[]) };
    Ok(set)
}

fn pipeline(gpu: &Gpu, layout: vk::PipelineLayout) -> Result<vk::Pipeline, Error> {
    let vk = &gpu.raw;
    let code = words(SHADER);
    let info = vk::ShaderModuleCreateInfo::default().code(&code);
    // SAFETY: as in `set_layout`; the module goes once the pipeline is made.
    let module = unsafe { vk.create_shader_module(&info, None) };
    let module = call("vkCreateShaderModule", module)?;
    let stage = vk::PipelineShaderStageCreateInfo::default()
        .stage(STAGE)
        .module(module)
        .name(c"main");
    let info = [vk::ComputePipelineCreateInfo::default()
        .stage(stage)
        .layout(layout)];
    // SAFETY: as above.
    let made = unsafe {
        let made = vk.create_compute_pipelines(vk::PipelineCache::null(), &info, None);
        vk.destroy_shader_module(module, None);
        made
    };
    let made = call("vkCreateComputePipelines", made.map_err(|(_, e)| e))?;
    let made = *made.first().ok_or(Error::NoFrame)?;
    gpu.keep_pipeline(made);
    Ok(made)
}

impl Shading {
    /// Of what is drawn into the dmabuf `from`.
    pub fn new(gpu: &Gpu, from: &Order, frame: Frame) -> Result<Self, Error> {
        let format = import::format(from.fourcc).ok_or(Error::NoFrame)?;
        let imported = import::create(&gpu.memory, from, vk::ImageUsageFlags::SAMPLED)?;
        let picture = gpu.adopt(imported);
        let view = gpu.view(picture, format, 0)?;
        let families = [gpu.shading.family, gpu.encoding.family];
        let (w, h) = frame.coded;
        let info = vk::BufferCreateInfo::default()
            .size(u64::from(w) * u64::from(h) * 3 / 2)
            .usage(vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_SRC);
        let info = match families[0] == families[1] {
            true => info,
            false => info
                .sharing_mode(vk::SharingMode::CONCURRENT)
                .queue_family_indices(&families),
        };
        let (nv12, _) = gpu.buffer(&info, vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
        let sets = [set_layout(gpu)?];
        let set = describe(gpu, sets[0], view, nv12)?;
        let size = [vk::PushConstantRange::default().stage_flags(STAGE).size(8)];
        let info = vk::PipelineLayoutCreateInfo::default()
            .set_layouts(&sets)
            .push_constant_ranges(&size);
        // SAFETY: as in `set_layout`.
        let layout = unsafe { gpu.raw.create_pipeline_layout(&info, None) };
        let layout = call("vkCreatePipelineLayout", layout)?;
        gpu.keep_layout(layout);
        Ok(Shading {
            picture,
            nv12,
            frame,
            commands: gpu.commands(gpu.shading)?,
            layout,
            pipeline: pipeline(gpu, layout)?,
            set,
        })
    }

    /// Takes the picture over from who draws it, or gives it back.
    fn pass(&self, gpu: &Gpu, from: u32, to: u32) {
        let all = vk::PipelineStageFlags2::ALL_COMMANDS;
        let barrier = [vk::ImageMemoryBarrier2::default()
            .image(self.picture)
            .old_layout(vk::ImageLayout::GENERAL)
            .new_layout(vk::ImageLayout::GENERAL)
            .src_stage_mask(all)
            .dst_stage_mask(all)
            .dst_access_mask(vk::AccessFlags2::MEMORY_READ)
            .src_queue_family_index(from)
            .dst_queue_family_index(to)
            .subresource_range(whole(0, 1))];
        let info = vk::DependencyInfo::default().image_memory_barriers(&barrier);
        // SAFETY: commands being recorded, and an image of the same device.
        unsafe { gpu.raw.cmd_pipeline_barrier2(self.commands, &info) };
    }

    /// Starts turning the picture as it is now; `done` is signalled then.
    pub fn start(&self, gpu: &Gpu, done: vk::Semaphore) -> Result<(), Error> {
        let (vk, commands) = (&gpu.raw, self.commands);
        let (w, h) = self.frame.coded;
        let once = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        let mut size = [0; 8];
        size[..4].copy_from_slice(&w.to_ne_bytes());
        size[4..].copy_from_slice(&h.to_ne_bytes());
        let compute = vk::PipelineBindPoint::COMPUTE;
        // SAFETY: the picture before was waited for, so the commands are not
        // in use; all they name lives as long as the device.
        unsafe {
            call(
                "vkBeginCommandBuffer",
                vk.begin_command_buffer(commands, &once),
            )?;
            self.pass(gpu, vk::QUEUE_FAMILY_FOREIGN_EXT, gpu.shading.family);
            vk.cmd_bind_pipeline(commands, compute, self.pipeline);
            vk.cmd_bind_descriptor_sets(commands, compute, self.layout, 0, &[self.set], &[]);
            vk.cmd_push_constants(commands, self.layout, STAGE, 0, &size);
            vk.cmd_dispatch(commands, w.div_ceil(TILE.0), h.div_ceil(TILE.1), 1);
            self.pass(gpu, gpu.shading.family, vk::QUEUE_FAMILY_FOREIGN_EXT);
            call("vkEndCommandBuffer", vk.end_command_buffer(commands))?;
            let (commands, done) = ([commands], [done]);
            let submit = [vk::SubmitInfo::default()
                .command_buffers(&commands)
                .signal_semaphores(&done)];
            let sent = vk.queue_submit(gpu.shading.raw, &submit, vk::Fence::null());
            call("vkQueueSubmit", sent)
        }
    }
}
