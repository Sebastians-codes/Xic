//! The pipeline cache kept on disk, so that a start does not need the
//! driver's shader compiler, which costs tens of megabytes and stays loaded.
//! The file is named after the GPU and driver that made it, and carries a
//! checksum: one that is cut short or damaged is ignored, never handed on.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use ash::vk;

use super::{Error, call};
use crate::log::Level;

const MAGIC: &[u8; 8] = b"xicpipe1";
/// Magic, length and checksum.
const HEADER: usize = 24;
/// Far more than a cache of our one pipeline.
const MOST: u64 = 16 << 20;

/// Where the cache is kept and for what: the GPU's ids, its driver's
/// version and the cache UUID it reports.
pub fn file(dir: &Path, ids: [u32; 3], uuid: &[u8; 16]) -> PathBuf {
    let [vendor, device, driver] = ids;
    let uuid: String = uuid.iter().map(|b| format!("{b:02x}")).collect();
    dir.join(format!(
        "pipelines-{vendor:04x}-{device:04x}-{driver:08x}-{uuid}.bin"
    ))
}

/// FNV-1a.
fn checksum(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn seal(data: &[u8]) -> Vec<u8> {
    let mut sealed = Vec::with_capacity(HEADER + data.len());
    sealed.extend_from_slice(MAGIC);
    sealed.extend_from_slice(&(data.len() as u64).to_le_bytes());
    sealed.extend_from_slice(&checksum(data).to_le_bytes());
    sealed.extend_from_slice(data);
    sealed
}

/// The data, if the file is whole and unchanged.
fn unseal(file: &[u8]) -> Option<&[u8]> {
    let (header, data) = file.split_at_checked(HEADER)?;
    let (magic, rest) = header.split_at(8);
    let (length, sum) = rest.split_at(8);
    let whole = magic == MAGIC
        && u64::from_le_bytes(length.try_into().ok()?) == data.len() as u64
        && u64::from_le_bytes(sum.try_into().ok()?) == checksum(data);
    whole.then_some(data)
}

fn load(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let file = fs::File::open(path).ok()?;
    file.take(MOST).read_to_end(&mut bytes).ok()?;
    unseal(&bytes).map(<[u8]>::to_vec)
}

/// Replaces the file in one step; it is ours alone to read.
fn save(path: &Path, data: &[u8]) -> io::Result<()> {
    let Some(dir) = path.parent() else {
        return Ok(());
    };
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let part = path.with_extension(format!("part-{}", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let written = options.open(&part).and_then(|mut f| {
        f.write_all(&seal(data))?;
        fs::rename(&part, path)
    });
    if written.is_err() {
        // Nothing more to do if it can't be removed either.
        let _ = fs::remove_file(&part);
    }
    written
}

/// Runs `build` with a pipeline cache filled from `path`, and writes back
/// what it added. Without a path there is no cache.
pub fn with<T>(
    device: &ash::Device,
    path: Option<&Path>,
    build: impl FnOnce(vk::PipelineCache) -> Result<T, Error>,
) -> Result<T, Error> {
    let Some(path) = path else {
        return build(vk::PipelineCache::null());
    };
    let kept = load(path).unwrap_or_default();
    // The driver checks the data's own header and ignores what isn't its.
    let info = vk::PipelineCacheCreateInfo::default().initial_data(&kept);
    // SAFETY: a live device; the data lives across the call, and is what the
    // driver gave before, unchanged by the checksum.
    let cache = unsafe { device.create_pipeline_cache(&info, None) };
    let cache = call("vkCreatePipelineCache", cache)?;
    let built = build(cache);
    // SAFETY: the cache just made, used by nothing else.
    let data = unsafe { device.get_pipeline_cache_data(cache) };
    // SAFETY: as above; pipelines made with it do not need it.
    unsafe { device.destroy_pipeline_cache(cache, None) };
    let new = data.ok().filter(|d| !d.is_empty() && *d != kept);
    if let Some(Err(error)) = new.filter(|_| built.is_ok()).map(|d| save(path, &d)) {
        crate::log!(Level::Warn, "the pipeline cache was not kept: {error}");
    }
    built
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_whole_file_as_it_was_written() {
        assert_eq!(unseal(&seal(b"compiled")), Some(&b"compiled"[..]));
    }

    #[test]
    fn rejects_a_file_cut_short_damaged_or_of_another_kind() {
        let sealed = seal(b"compiled");
        for length in 0..sealed.len() {
            assert_eq!(unseal(&sealed[..length]), None, "{length}");
        }
        for at in 0..sealed.len() {
            let mut damaged = sealed.clone();
            damaged[at] ^= 1;
            assert_eq!(unseal(&damaged), None, "{at}");
        }
        assert_eq!(unseal(b"some other file entirely, long enough"), None);
    }

    #[test]
    fn a_driver_or_gpu_has_a_file_of_its_own() {
        let name = |ids, uuid| file(Path::new("/c"), ids, &uuid);
        let first = name([1, 2, 3], [0; 16]);
        assert_ne!(first, name([1, 2, 4], [0; 16]));
        assert_ne!(first, name([1, 5, 3], [0; 16]));
        assert_ne!(first, name([1, 2, 3], [9; 16]));
    }
}
