//! Clients' buffers as textures: one array of them for the shader, the copies
//! that bring shared memory up to date, and dmabufs sampled where they are. No pixel is kept on the CPU side: rows
//! go straight from the client's memory into the staging buffer.

use std::sync::Arc;

use ash::vk;
use layout::Size;

use super::ahead::{Found, Handles, Import, Importer, Order};
use super::buffer::Buffer;
use super::cache::{SLOTS, Upload};
use super::device::Device;
use super::hostmem::{Imports, Source};
use super::image::{colour_range, extent};
use super::import;
use super::pipeline::FORMAT;
use super::staging::Keep;
use super::{Error, call};
use crate::render::cpu::Pixels;
use crate::surface::dmabuf::Dmabuf;

mod array;

/// What an upload pass recorded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// There are commands to submit before the draw.
    pub before: bool,
    /// And after it, giving clients' dmabufs back.
    pub after: bool,
    /// There was no staging memory: the copies are to be tried again.
    pub retry: bool,
    /// Copies read clients' memory where it is.
    pub reads_clients: bool,
}

#[derive(Default)]
struct Texture {
    /// A client's dmabuf, which it holds between our frames.
    imported: bool,
    handles: Handles,
    /// Whose `handles` are, if they were made ahead.
    ahead: Option<Arc<Import>>,
}

pub struct Textures {
    device: ash::Device,
    pub layout: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    pub set: vk::DescriptorSet,
    sampler: vk::Sampler,
    slots: Vec<Texture>,
    /// Let go while the frame was recorded, and freed once it is submitted.
    parted: Vec<Texture>,
    staging: Option<Buffer>,
    /// Frees what is let go, off the loop.
    importer: Importer,
    /// Pools the GPU copies from where they are, and for each upload of the
    /// frame being recorded, where; reused.
    imports: Imports,
    sources: Vec<Option<Source>>,
    /// The words the last frame needed of it, and how long it has been more
    /// than needed.
    used: usize,
    keep: Keep,
    family: u32,
}

impl Drop for Textures {
    fn drop(&mut self) {
        for slot in 0..self.slots.len() as u32 {
            self.discard(slot);
        }
        self.free_discarded();
        // SAFETY: our own objects (null ones are ignored); destroying the pool
        // frees the set.
        unsafe {
            self.device.destroy_descriptor_pool(self.pool, None);
            self.device.destroy_descriptor_set_layout(self.layout, None);
            self.device.destroy_sampler(self.sampler, None);
        }
    }
}

impl Textures {
    pub fn new(device: &Device, importer: Importer) -> Result<Self, Error> {
        let family = device.family;
        let mut textures = Textures {
            device: device.raw.clone(),
            layout: vk::DescriptorSetLayout::null(),
            pool: vk::DescriptorPool::null(),
            set: vk::DescriptorSet::null(),
            sampler: vk::Sampler::null(),
            slots: (0..SLOTS).map(|_| Texture::default()).collect(),
            parted: Vec::with_capacity(SLOTS as usize),
            staging: None,
            importer,
            imports: Imports::new(device),
            sources: Vec::new(),
            used: 0,
            keep: Keep::default(),
            family,
        };
        textures.describe()?;
        Ok(textures)
    }

    /// Whether clients' memory is read where it is.
    pub fn imports_client_memory(&self) -> bool {
        self.imports.available()
    }

    /// Empties a slot; `free_discarded` destroys what was in it. Nothing may
    /// be drawing.
    pub fn discard(&mut self, slot: u32) {
        let Some(texture) = self.slots.get_mut(slot as usize) else {
            return;
        };
        let old = std::mem::take(texture);
        if old.handles != Handles::default() {
            self.parted.push(old);
        }
    }

    /// Has what was discarded destroyed. Only once the frame is submitted:
    /// the driver would keep the submit waiting for as long as it frees.
    pub fn free_discarded(&mut self) {
        for old in self.parted.drain(..) {
            // One made ahead is freed with its buffer, or now if that is gone.
            if old.ahead.is_some() {
                continue;
            }
            // Unused: discarded with nothing drawing, and in no frame since.
            if let Err(handles) = self.importer.free(old.handles) {
                import::destroy(&self.device, handles);
            }
        }
    }

    fn make(&mut self, device: &Device, slot: u32, size: Size) -> Result<(), Error> {
        self.discard(slot);
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(FORMAT)
            .extent(extent(size))
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST);
        let texture = &mut self.slots[slot as usize].handles;
        // SAFETY: a live device; each object is kept in the slot, which
        // destroys it.
        unsafe {
            texture.image = call("vkCreateImage", self.device.create_image(&info, None))?;
            let needs = self.device.get_image_memory_requirements(texture.image);
            texture.memory = device.memory.allocate(
                needs,
                vk::MemoryPropertyFlags::DEVICE_LOCAL,
                vk::MemoryPropertyFlags::empty(),
            )?;
            call(
                "vkBindImageMemory",
                self.device
                    .bind_image_memory(texture.image, texture.memory, 0),
            )?;
        }
        texture.view = import::view(&self.device, texture.image, FORMAT)?;
        let view = texture.view;
        self.point(slot, view, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        Ok(())
    }

    /// Takes a client's dmabuf into a slot: what was made of it ahead, or
    /// made now if that could not be.
    fn import(&mut self, device: &Device, slot: u32, dmabuf: &Dmabuf) -> Result<(), Error> {
        self.discard(slot);
        let early = dmabuf.early.as_ref().map(|early| &early.import);
        let found = early.map_or(Found::Nothing, |i| i.found(self.device.handle()));
        let (handles, ahead) = match found {
            Found::Made(handles) => (handles, early.cloned()),
            Found::Refused => return Err(Error::NoFrame),
            Found::Nothing => {
                let order = Order::of(dmabuf);
                (import::texture(&device.memory, &order)?, None)
            }
        };
        self.slots[slot as usize] = Texture {
            imported: true,
            handles,
            ahead,
        };
        self.point(slot, handles.view, vk::ImageLayout::GENERAL);
        Ok(())
    }

    /// Takes a client's dmabuf from it before we sample it, or gives it back.
    fn hand(&self, cmd: vk::CommandBuffer, slot: u32, take: bool) {
        let Some(texture) = self.slots.get(slot as usize).filter(|t| t.imported) else {
            return;
        };
        let (client, ours) = (vk::QUEUE_FAMILY_FOREIGN_EXT, self.family);
        let (from, to) = match take {
            true => (client, ours),
            false => (ours, client),
        };
        let read = vk::AccessFlags::SHADER_READ;
        let (wrote, reads) = match take {
            true => (vk::AccessFlags::empty(), read),
            false => (read, vk::AccessFlags::empty()),
        };
        let barrier = vk::ImageMemoryBarrier::default()
            .image(texture.handles.image)
            .subresource_range(colour_range())
            .old_layout(vk::ImageLayout::GENERAL)
            .new_layout(vk::ImageLayout::GENERAL)
            .src_queue_family_index(from)
            .dst_queue_family_index(to)
            .src_access_mask(wrote)
            .dst_access_mask(reads);
        // SAFETY: `cmd` is recording and the image is the slot's.
        unsafe {
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier],
            );
        }
    }

    /// Gives back what large uploads took, once they have stopped. Nothing
    /// may be in flight.
    pub fn trim(&mut self) {
        let held = self.staging.as_ref().map_or(0, |b| b.words);
        if self.keep.give_back(held, std::mem::take(&mut self.used)) {
            self.staging = None;
        }
    }

    /// Staging memory for `words`; false if there is none to be had.
    fn staging(&mut self, device: &Device, words: usize) -> bool {
        if self.staging.as_ref().is_none_or(|b| b.words < words) {
            self.staging = None;
            let usage = vk::BufferUsageFlags::TRANSFER_SRC;
            self.staging = Buffer::new(device, Keep::size(words), usage).ok();
        }
        self.staging.is_some()
    }

    /// Records what a frame's textures need: into `before` the copies that
    /// `uploads` ask for, reading the pixels now, and taking the dmabufs in
    /// `imported` from their clients; into `after` giving those back. A
    /// texture that cannot be made is named in `refused` and costs nobody
    /// else anything. Nothing may be in flight.
    pub fn record(
        &mut self,
        device: &Device,
        [before, after]: [vk::CommandBuffer; 2],
        (uploads, imported): (&[Upload], &[u32]),
        pixels: &mut impl Pixels,
        refused: &mut Vec<u32>,
    ) -> Result<Recorded, Error> {
        let words = self
            .imports
            .sources(device, uploads, pixels, &mut self.sources);
        self.used = words;
        let retry = words > 0 && !self.staging(device, words);
        for upload in uploads.iter().filter(|u| u.image.import.is_some()) {
            let made = match pixels.dmabuf(upload.key) {
                Some(dmabuf) => self.import(device, upload.slot, dmabuf),
                None => Err(Error::NoFrame),
            };
            if made.is_err() {
                self.discard(upload.slot);
                refused.push(upload.slot);
            }
        }
        let copied = uploads.iter().any(|u| u.image.import.is_none());
        let copies = copied && !retry;
        let reads_clients = copies && self.sources.iter().any(Option::is_some);
        let recorded = Recorded {
            before: copies || !imported.is_empty(),
            after: !imported.is_empty(),
            retry,
            reads_clients,
        };
        if recorded.before {
            self.begin(before)?;
            imported
                .iter()
                .for_each(|&slot| self.hand(before, slot, true));
            if copies {
                self.copies(device, before, uploads, pixels, refused)?;
            }
            self.end(before)?;
        }
        if recorded.after {
            self.begin(after)?;
            imported
                .iter()
                .for_each(|&slot| self.hand(after, slot, false));
            self.end(after)?;
        }
        Ok(recorded)
    }

    fn begin(&self, cmd: vk::CommandBuffer) -> Result<(), Error> {
        let begin = vk::CommandBufferBeginInfo::default()
            .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT);
        // SAFETY: our command buffer, not in flight.
        call("vkBeginCommandBuffer", unsafe {
            self.device.begin_command_buffer(cmd, &begin)
        })
    }

    fn end(&self, cmd: vk::CommandBuffer) -> Result<(), Error> {
        // SAFETY: a buffer begun by `begin`.
        call("vkEndCommandBuffer", unsafe {
            self.device.end_command_buffer(cmd)
        })
    }

    /// Records into `cmd` the copies from clients' memory.
    fn copies(
        &mut self,
        device: &Device,
        cmd: vk::CommandBuffer,
        uploads: &[Upload],
        pixels: &mut impl Pixels,
        refused: &mut Vec<u32>,
    ) -> Result<(), Error> {
        let mut at = 0;
        for (index, upload) in uploads.iter().enumerate() {
            if upload.image.import.is_some() {
                continue;
            }
            if upload.create {
                let size = Size {
                    w: upload.image.width,
                    h: upload.image.height,
                };
                if self.make(device, upload.slot, size).is_err() {
                    self.discard(upload.slot);
                    refused.push(upload.slot);
                }
            }
            if refused.contains(&upload.slot) {
                continue;
            }
            let source = match self.sources.get(index).copied().flatten() {
                Some(source) => {
                    pixels.pin(upload.key);
                    source
                }
                None => {
                    self.fill(at, upload, pixels);
                    let Some(staging) = &self.staging else {
                        continue;
                    };
                    let source = Source {
                        buffer: staging.raw,
                        offset: at as u64 * 4,
                        row: 0,
                    };
                    at += upload.area.size.w as usize * upload.area.size.h as usize;
                    source
                }
            };
            self.copy(cmd, source, upload);
        }
        Ok(())
    }

    /// Reads the rows of an upload into the staging buffer at word `at`.
    fn fill(&mut self, at: usize, upload: &Upload, pixels: &mut impl Pixels) {
        let Some(staging) = &mut self.staging else {
            return;
        };
        let area = upload.area;
        let width = area.size.w as usize;
        let rows = staging.words()[at..].chunks_exact_mut(width);
        for (y, row) in (area.loc.y..area.bottom()).zip(rows) {
            // Memory a client took away shows as nothing.
            if !pixels.read(upload.key, (area.loc.x, y), row) {
                row.fill(0);
            }
        }
    }

    fn copy(&self, cmd: vk::CommandBuffer, source: Source, upload: &Upload) {
        let Some(texture) = self.slots.get(upload.slot as usize) else {
            return;
        };
        let area = upload.area;
        let region = vk::BufferImageCopy::default()
            .buffer_offset(source.offset)
            .buffer_row_length(source.row)
            .image_subresource(vk::ImageSubresourceLayers {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                mip_level: 0,
                base_array_layer: 0,
                layer_count: 1,
            })
            .image_offset(vk::Offset3D {
                x: area.loc.x,
                y: area.loc.y,
                z: 0,
            })
            .image_extent(extent(area.size));
        let before = match upload.create {
            true => vk::ImageLayout::UNDEFINED,
            false => vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
        };
        let barrier = vk::ImageMemoryBarrier::default()
            .image(texture.handles.image)
            .subresource_range(colour_range());
        let to_copy = barrier
            .old_layout(before)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE);
        let to_read = barrier
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ);
        // SAFETY: `cmd` is recording; the texture and buffer are ours and the
        // area lies within the texture.
        unsafe {
            use vk::PipelineStageFlags as Stage;
            let none = vk::DependencyFlags::empty();
            let (reading, copying) = (Stage::FRAGMENT_SHADER, Stage::TRANSFER);
            self.device
                .cmd_pipeline_barrier(cmd, reading, copying, none, &[], &[], &[to_copy]);
            self.device.cmd_copy_buffer_to_image(
                cmd,
                source.buffer,
                texture.handles.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            self.device
                .cmd_pipeline_barrier(cmd, copying, reading, none, &[], &[], &[to_read]);
        }
    }
}
