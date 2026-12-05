//! Clients' shared memory the GPU copies from where it is
//! (`VK_EXT_external_memory_host`), so no pixel passes through the CPU. Only
//! files sealed against shrinking and without holes are offered, and only
//! small ones are taken: importing pins every page. Each pool is imported
//! through a mapping of our own, so that the client resizing its pool moves
//! nothing we hold; an import unused for a while is let go. A client that
//! punches a hole in a file and writes there again gives the file new pages,
//! which an import made before does not see.

use std::os::fd::AsFd;

use ash::vk;

use super::cache::Upload;
use super::device::Device;
use crate::backend::mapping::Pinned;
use crate::backend::shm;
use crate::log::Level;
use crate::render::cpu::{Host, Pixels};

/// The most pools kept imported, and the largest: the device keeps their
/// pages in memory.
const MOST: usize = 64;
const LARGEST: usize = 64 << 20;
/// Frames an import is kept while nothing is copied from it.
const IDLE: u32 = 120;

/// Where one upload's pixels are copied from.
#[derive(Clone, Copy)]
pub struct Source {
    pub buffer: vk::Buffer,
    pub offset: u64,
    /// Pixels from one row to the next; 0 for rows end to end.
    pub row: u32,
}

struct Imported {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    /// Unmapped after the memory is freed.
    _pages: Pinned,
}

struct Entry {
    pool: u64,
    /// `None`: the driver refused it, and it is not asked again.
    imported: Option<Imported>,
    unused: u32,
}

pub struct Imports {
    device: ash::Device,
    /// `None` when the GPU cannot import host memory.
    functions: Option<ash::ext::external_memory_host::Device>,
    entries: Vec<Entry>,
}

impl Drop for Imports {
    fn drop(&mut self) {
        while let Some(entry) = self.entries.pop() {
            self.destroy(entry);
        }
    }
}

impl Imports {
    pub fn new(device: &Device) -> Self {
        let functions = (device.host_alignment > 0)
            .then(|| ash::ext::external_memory_host::Device::new(device.instance(), &device.raw));
        let mut imports = Imports {
            device: device.raw.clone(),
            functions,
            entries: Vec::new(),
        };
        // Some drivers offer the extension and take no memory of a file:
        // RADV asks the kernel for anonymous pages only.
        if imports.available() && !imports.takes_files(device) {
            let why = "this GPU imports no memory of a file";
            crate::log!(
                Level::Info,
                "clients' memory is copied through the CPU: {why}"
            );
            imports.functions = None;
        }
        imports
    }

    /// Whether clients' memory is read where it is at all.
    pub fn available(&self) -> bool {
        self.functions.is_some()
    }

    /// Tries an empty file as a client's pool would be.
    fn takes_files(&mut self, device: &Device) -> bool {
        let length = device.host_alignment.max(4096);
        let Ok(file) = shm::anonymous(length) else {
            return false;
        };
        let probe = Host {
            pool: 0,
            file: file.as_fd(),
            length: length as usize,
            offset: 0,
            stride: 4,
        };
        let Some(imported) = self.import(device, &probe) else {
            return false;
        };
        self.destroy(Entry {
            pool: 0,
            imported: Some(imported),
            unused: 0,
        });
        true
    }

    /// Notes in `into`, for each upload of a frame about to be recorded,
    /// whether it can be copied from its client's memory, and returns the
    /// words the others need staged. Nothing may be in flight.
    pub fn sources(
        &mut self,
        device: &Device,
        uploads: &[Upload],
        pixels: &impl Pixels,
        into: &mut Vec<Option<Source>>,
    ) -> usize {
        self.age();
        into.clear();
        let mut words = 0;
        for upload in uploads {
            let area = upload.area;
            let copied = upload.image.import.is_none();
            let found = copied.then(|| pixels.host(upload.key)).flatten();
            let found = found.and_then(|host| {
                let first = area.loc.y as u64 * host.stride as u64 + area.loc.x as u64 * 4;
                Some(Source {
                    buffer: self.buffer(device, &host)?,
                    offset: host.offset as u64 + first,
                    row: (host.stride / 4) as u32,
                })
            });
            if copied && found.is_none() {
                words += area.size.w as usize * area.size.h as usize;
            }
            into.push(found);
        }
        words
    }

    /// A buffer over the pool `host` names, if the GPU can read it there.
    pub fn buffer(&mut self, device: &Device, host: &Host<'_>) -> Option<vk::Buffer> {
        self.functions.as_ref()?;
        if host.length > LARGEST {
            return None;
        }
        let at = match self.entries.iter().position(|e| e.pool == host.pool) {
            Some(at) => at,
            None => {
                if self.entries.len() == MOST {
                    return None;
                }
                let imported = self.import(device, host);
                let how = match imported {
                    Some(_) => "read where it is",
                    None => "copied through the CPU: the driver refused it",
                };
                crate::log!(Level::Debug, "a pool of {} bytes is {how}", host.length);
                self.entries.push(Entry {
                    pool: host.pool,
                    imported,
                    unused: 0,
                });
                self.entries.len() - 1
            }
        };
        let entry = &mut self.entries[at];
        entry.unused = 0;
        entry.imported.as_ref().map(|i| i.buffer)
    }

    /// A frame begins. Nothing may be in flight.
    fn age(&mut self) {
        let mut at = 0;
        while at < self.entries.len() {
            self.entries[at].unused += 1;
            match self.entries[at].unused > IDLE {
                true => {
                    let gone = self.entries.swap_remove(at);
                    self.destroy(gone);
                }
                false => at += 1,
            }
        }
    }

    fn destroy(&mut self, entry: Entry) {
        if let Some(imported) = entry.imported {
            // SAFETY: our own objects, unused: nothing is in flight.
            unsafe {
                self.device.destroy_buffer(imported.buffer, None);
                self.device.free_memory(imported.memory, None);
            }
        }
    }

    fn import(&self, device: &Device, host: &Host<'_>) -> Option<Imported> {
        let functions = self.functions.as_ref()?;
        let length = host.length as u64;
        if !length.is_multiple_of(device.host_alignment) {
            return None;
        }
        let pages = Pinned::new(host.file, host.length).ok()?;
        let kind = vk::ExternalMemoryHandleTypeFlags::HOST_ALLOCATION_EXT;
        let mut external = vk::ExternalMemoryBufferCreateInfo::default().handle_types(kind);
        let info = vk::BufferCreateInfo::default()
            .size(length)
            .usage(vk::BufferUsageFlags::TRANSFER_SRC)
            .push_next(&mut external);
        // SAFETY: a live device; the info lives across the call.
        let buffer = unsafe { self.device.create_buffer(&info, None) }.ok()?;
        let mut found = vk::MemoryHostPointerPropertiesEXT::default();
        let ask = functions.fp().get_memory_host_pointer_properties_ext;
        // SAFETY: the extension is enabled on this device; the pointer is to
        // mapped pages, aligned as asked.
        let asked = unsafe { ask(functions.device(), kind, pages.at(), &mut found) };
        // SAFETY: the buffer just made.
        let needs = unsafe { self.device.get_buffer_memory_requirements(buffer) };
        let types = needs.memory_type_bits & found.memory_type_bits;
        let fits = asked == vk::Result::SUCCESS && types != 0 && needs.size <= length;
        let mut from = vk::ImportMemoryHostPointerInfoEXT::default()
            .handle_type(kind)
            .host_pointer(pages.at().cast_mut());
        let allocate = vk::MemoryAllocateInfo::default()
            .allocation_size(length)
            .memory_type_index(types.trailing_zeros())
            .push_next(&mut from);
        // SAFETY: the pages stay mapped until after the memory is freed.
        let memory = fits.then(|| unsafe { self.device.allocate_memory(&allocate, None) });
        let bound = memory.and_then(Result::ok).filter(|&memory| {
            // SAFETY: memory of a type the buffer takes, bound once.
            let bound = unsafe { self.device.bind_buffer_memory(buffer, memory, 0) };
            if bound.is_err() {
                // SAFETY: just allocated, never used.
                unsafe { self.device.free_memory(memory, None) };
            }
            bound.is_ok()
        });
        match bound {
            Some(memory) => Some(Imported {
                buffer,
                memory,
                _pages: pages,
            }),
            None => {
                // SAFETY: never used.
                unsafe { self.device.destroy_buffer(buffer, None) };
                None
            }
        }
    }
}
