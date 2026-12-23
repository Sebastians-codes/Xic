//! A stand-in for a game: draws 2560x1600 pictures of a set cost into images
//! of its own, on the graphics queue, and says how long each took.
//!   load ROUNDS HZ SECONDS [high]
//! ROUNDS is the cost of a pixel; HZ the frames begun a second, 0 for as many
//! as the GPU makes with two under way. `load 0 60 N high` is one plain copy
//! of the picture 60 times a second on a high priority queue, as xic makes
//! for a capture. No window is opened and nothing is shown.

use std::ffi::CStr;
use std::time::{Duration, Instant};

use ash::vk;

const SIZE: vk::Extent2D = vk::Extent2D {
    width: 2560,
    height: 1600,
};
const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
const REFRESH_MS: f64 = 1000.0 / 165.0;
static VERT: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/vert.spv"));
static FRAG: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/frag.spv"));

type Res<T> = Result<T, Box<dyn std::error::Error>>;

struct Image {
    raw: vk::Image,
    view: vk::ImageView,
}

fn image(vk: &ash::Device, memory: &vk::PhysicalDeviceMemoryProperties) -> Res<Image> {
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(FORMAT)
        .extent(SIZE.into())
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .usage(
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::SAMPLED
                | vk::ImageUsageFlags::TRANSFER_DST,
        );
    unsafe {
        let raw = vk.create_image(&info, None)?;
        let needs = vk.get_image_memory_requirements(raw);
        let kind = (0..memory.memory_type_count)
            .find(|&i| {
                let flags = memory.memory_types[i as usize].property_flags;
                needs.memory_type_bits & (1 << i) != 0
                    && flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL)
            })
            .ok_or("no memory of the GPU's own")?;
        let info = vk::MemoryAllocateInfo::default()
            .allocation_size(needs.size)
            .memory_type_index(kind);
        vk.bind_image_memory(raw, vk.allocate_memory(&info, None)?, 0)?;
        let info = vk::ImageViewCreateInfo::default()
            .image(raw)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(FORMAT)
            .subresource_range(WHOLE);
        Ok(Image {
            raw,
            view: vk.create_image_view(&info, None)?,
        })
    }
}

const WHOLE: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

fn turn(
    vk: &ash::Device,
    cb: vk::CommandBuffer,
    image: vk::Image,
    old: vk::ImageLayout,
    new: vk::ImageLayout,
) {
    let barrier = vk::ImageMemoryBarrier::default()
        .image(image)
        .old_layout(old)
        .new_layout(new)
        .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
        .dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .subresource_range(WHOLE);
    let all = vk::PipelineStageFlags::ALL_COMMANDS;
    unsafe {
        vk.cmd_pipeline_barrier(
            cb,
            all,
            all,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &[barrier],
        )
    };
}

fn module(vk: &ash::Device, code: &[u8]) -> Res<vk::ShaderModule> {
    let words = ash::util::read_spv(&mut std::io::Cursor::new(code))?;
    Ok(unsafe {
        vk.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)?
    })
}

fn at(sorted: &[f64], share: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * share) as usize]
}

fn main() -> Res<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, rounds, hz, seconds, rest @ ..] = args.as_slice() else {
        return Err("usage: load ROUNDS HZ SECONDS [high]".into());
    };
    let (rounds, hz, seconds): (u32, f64, f64) = (rounds.parse()?, hz.parse()?, seconds.parse()?);
    let high = rest.iter().any(|a| a == "high");
    unsafe {
        let entry = ash::Entry::linked();
        let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
        let instance = entry.create_instance(
            &vk::InstanceCreateInfo::default().application_info(&app),
            None,
        )?;
        let gpu = instance
            .enumerate_physical_devices()?
            .into_iter()
            .find(|&g| instance.get_physical_device_properties(g).vendor_id == 0x10de)
            .ok_or("no NVIDIA GPU")?;
        let memory = instance.get_physical_device_memory_properties(gpu);
        let tick = f64::from(
            instance
                .get_physical_device_properties(gpu)
                .limits
                .timestamp_period,
        ) / 1e6;

        let mut global = vk::DeviceQueueGlobalPriorityCreateInfoKHR::default()
            .global_priority(vk::QueueGlobalPriorityKHR::HIGH);
        let mut queue = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(0)
            .queue_priorities(&[1.0]);
        let mut names: Vec<&CStr> = Vec::new();
        if high {
            queue = queue.push_next(&mut global);
            names.push(ash::ext::global_priority::NAME);
        }
        let names: Vec<_> = names.iter().map(|n| n.as_ptr()).collect();
        let mut modern = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true);
        let queues = [queue];
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&names)
            .push_next(&mut modern);
        let vk = instance.create_device(gpu, &info, None)?;
        let queue = vk.get_device_queue(0, 0);

        let from = image(&vk, &memory)?;
        let into = [image(&vk, &memory)?, image(&vk, &memory)?];
        let sampler = vk.create_sampler(&vk::SamplerCreateInfo::default(), None)?;
        let samplers = [sampler];
        let binding = [vk::DescriptorSetLayoutBinding::default()
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            .immutable_samplers(&samplers)];
        let layouts = [vk.create_descriptor_set_layout(
            &vk::DescriptorSetLayoutCreateInfo::default().bindings(&binding),
            None,
        )?];
        let sizes = [vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)];
        let pool = vk.create_descriptor_pool(
            &vk::DescriptorPoolCreateInfo::default()
                .max_sets(1)
                .pool_sizes(&sizes),
            None,
        )?;
        let info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(pool)
            .set_layouts(&layouts);
        let set = vk.allocate_descriptor_sets(&info)?[0];
        let read = vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL;
        let what = [vk::DescriptorImageInfo::default()
            .image_view(from.view)
            .image_layout(read)];
        let write = vk::WriteDescriptorSet::default()
            .dst_set(set)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&what);
        vk.update_descriptor_sets(&[write], &[]);
        let push = [vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            .size(8)];
        let layout = vk.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default()
                .set_layouts(&layouts)
                .push_constant_ranges(&push),
            None,
        )?;
        let stages = [
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::VERTEX)
                .module(module(&vk, VERT)?)
                .name(c"main"),
            vk::PipelineShaderStageCreateInfo::default()
                .stage(vk::ShaderStageFlags::FRAGMENT)
                .module(module(&vk, FRAG)?)
                .name(c"main"),
        ];
        let (vertex, assembly) = (
            vk::PipelineVertexInputStateCreateInfo::default(),
            vk::PipelineInputAssemblyStateCreateInfo::default()
                .topology(vk::PrimitiveTopology::TRIANGLE_LIST),
        );
        let area = vk::Rect2D {
            offset: vk::Offset2D::default(),
            extent: SIZE,
        };
        let scissors = [area];
        let views = [vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: SIZE.width as f32,
            height: SIZE.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        }];
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewports(&views)
            .scissors(&scissors);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.0);
        let samples = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let mask = [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&mask);
        let mut target =
            vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&[FORMAT]);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .color_blend_state(&blend)
            .layout(layout)
            .push_next(&mut target);
        let pipeline = vk
            .create_graphics_pipelines(vk::PipelineCache::null(), &[info], None)
            .map_err(|(_, e)| e)?[0];

        let info = vk::CommandPoolCreateInfo::default()
            .queue_family_index(0)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let commands = vk.create_command_pool(&info, None)?;
        let info = vk::CommandBufferAllocateInfo::default()
            .command_pool(commands)
            .command_buffer_count(2);
        let buffers = vk.allocate_command_buffers(&info)?;
        let fence = || vk.create_fence(&vk::FenceCreateInfo::default(), None);
        let fences = [fence()?, fence()?];
        let info = vk::QueryPoolCreateInfo::default()
            .query_type(vk::QueryType::TIMESTAMP)
            .query_count(4);
        let stamps = vk.create_query_pool(&info, None)?;

        // Something to read: one colour, which the driver may keep compressed, so
        // the reads may cost less memory traffic than a game's.
        let once = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        vk.begin_command_buffer(buffers[0], &once)?;
        let general = vk::ImageLayout::GENERAL;
        turn(
            &vk,
            buffers[0],
            from.raw,
            vk::ImageLayout::UNDEFINED,
            general,
        );
        let grey = vk::ClearColorValue {
            float32: [0.2, 0.4, 0.6, 1.0],
        };
        vk.cmd_clear_color_image(buffers[0], from.raw, general, &grey, &[WHOLE]);
        turn(&vk, buffers[0], from.raw, general, read);
        vk.end_command_buffer(buffers[0])?;
        vk.queue_submit(
            queue,
            &[vk::SubmitInfo::default().command_buffers(&buffers[..1])],
            fences[0],
        )?;
        vk.wait_for_fences(&fences[..1], true, u64::MAX)?;
        vk.reset_fences(&fences[..1])?;

        let mut frame = 0u32;
        let mut submit = |slot: usize| -> Res<()> {
            let cb = buffers[slot];
            vk.begin_command_buffer(cb, &once)?;
            let first = slot as u32 * 2;
            vk.cmd_reset_query_pool(cb, stamps, first, 2);
            vk.cmd_write_timestamp(cb, vk::PipelineStageFlags::TOP_OF_PIPE, stamps, first);
            let into = &into[slot];
            let drawn = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
            turn(&vk, cb, into.raw, vk::ImageLayout::UNDEFINED, drawn);
            let attachment = [vk::RenderingAttachmentInfo::default()
                .image_view(into.view)
                .image_layout(drawn)
                .load_op(vk::AttachmentLoadOp::DONT_CARE)
                .store_op(vk::AttachmentStoreOp::STORE)];
            let info = vk::RenderingInfo::default()
                .render_area(area)
                .layer_count(1)
                .color_attachments(&attachment);
            vk.cmd_begin_rendering(cb, &info);
            vk.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, pipeline);
            vk.cmd_bind_descriptor_sets(
                cb,
                vk::PipelineBindPoint::GRAPHICS,
                layout,
                0,
                &[set],
                &[],
            );
            let mut bytes = [0; 8];
            bytes[..4].copy_from_slice(&rounds.to_ne_bytes());
            bytes[4..].copy_from_slice(&frame.to_ne_bytes());
            vk.cmd_push_constants(cb, layout, vk::ShaderStageFlags::FRAGMENT, 0, &bytes);
            vk.cmd_draw(cb, 3, 1, 0, 0);
            vk.cmd_end_rendering(cb);
            vk.cmd_write_timestamp(
                cb,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                stamps,
                first + 1,
            );
            vk.end_command_buffer(cb)?;
            vk.queue_submit(
                queue,
                &[vk::SubmitInfo::default().command_buffers(&[cb])],
                fences[slot],
            )?;
            frame += 1;
            Ok(())
        };
        let finish = |slot: usize| -> Res<f64> {
            vk.wait_for_fences(&[fences[slot]], true, u64::MAX)?;
            vk.reset_fences(&[fences[slot]])?;
            let mut took = [0u64; 2];
            vk.get_query_pool_results(
                stamps,
                slot as u32 * 2,
                &mut took,
                vk::QueryResultFlags::TYPE_64,
            )?;
            Ok((took[1] - took[0]) as f64 * tick)
        };

        // Half a second first, for the clocks to rise.
        let (mut took, mut whole) = (Vec::with_capacity(100_000), Vec::with_capacity(100_000));
        let start = Instant::now();
        let warm = Duration::from_millis(500);
        let end = warm + Duration::from_secs_f64(seconds);
        if hz > 0.0 {
            for n in 0u32.. {
                let due = Duration::from_secs_f64(f64::from(n) / hz);
                if due >= end {
                    break;
                }
                std::thread::sleep(due.saturating_sub(start.elapsed()));
                submit(0)?;
                let gpu = finish(0)?;
                if due >= warm {
                    took.push(gpu);
                    whole.push((start.elapsed() - due).as_secs_f64() * 1000.0);
                }
            }
        } else {
            submit(0)?;
            submit(1)?;
            let (mut slot, mut last) = (0, start.elapsed());
            while last < end {
                let gpu = finish(slot)?;
                let now = start.elapsed();
                if now >= warm {
                    took.push(gpu);
                    whole.push((now - last).as_secs_f64() * 1000.0);
                }
                last = now;
                submit(slot)?;
                slot ^= 1;
            }
        }
        vk.device_wait_idle()?;
        let late = whole.iter().filter(|&&ms| ms > REFRESH_MS).count();
        let count = whole.len() as f64;
        for list in [&mut took, &mut whole] {
            list.sort_by(f64::total_cmp);
        }
        println!(
            "{:6.1} fps  gpu ms {:.2} p99 {:.2}  frame ms {:.2} p95 {:.2} p99 {:.2} p99.9 {:.2} max {:.2}  over {REFRESH_MS:.2} ms: {:.2}%",
            count / seconds,
            at(&took, 0.5),
            at(&took, 0.99),
            at(&whole, 0.5),
            at(&whole, 0.95),
            at(&whole, 0.99),
            at(&whole, 0.999),
            at(&whole, 1.0),
            late as f64 * 100.0 / count,
        );
    }
    Ok(())
}
