//! Album art for the now-playing panel (NpContent.qml `IconImage`).
//!
//! MPRIS gives an `mpris:artUrl`: `https://…` (Spotify, browsers) or
//! `file://…` (mpv, local players). A worker thread fetches it — `https`
//! through the system `curl` into `~/.cache/xiq/art/`, so xiq links no TLS
//! stack — and decodes JPEG/PNG with the pure-Rust `zune` decoders. When a
//! picture is ready the worker writes a byte to a pipe whose read end joins
//! the main `poll()`, so the loop wakes only then.
//!
//! Only the newest request matters: a burst of track changes collapses to
//! the last URL. Scaling (cover-crop to the art square) is pure and tested.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};

use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;

/// A decoded picture, straight (non-premultiplied) RGBA8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

pub struct ArtLoader {
    tx: Sender<String>,
    done: Receiver<(String, Option<Image>)>,
    wake: OwnedFd,
}

impl ArtLoader {
    pub fn spawn() -> Option<Self> {
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return None;
        }
        let (wake, wake_w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let (tx, rx) = channel::<String>();
        let (done_tx, done) = channel();
        std::thread::spawn(move || {
            while let Ok(mut url) = rx.recv() {
                // Collapse a burst of requests to the newest.
                while let Ok(newer) = rx.try_recv() {
                    url = newer;
                }
                let img = load(&url);
                if done_tx.send((url, img)).is_err() {
                    break;
                }
                unsafe { libc::write(wake_w.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
            }
        });
        Some(Self { tx, done, wake })
    }

    pub fn request(&self, url: &str) {
        let _ = self.tx.send(url.to_string());
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    /// Drain the wake pipe and return finished loads (url, image).
    pub fn take(&self) -> Vec<(String, Option<Image>)> {
        let mut sink = [0u8; 64];
        while unsafe { libc::read(self.wake.as_raw_fd(), sink.as_mut_ptr().cast(), sink.len()) } > 0 {}
        self.done.try_iter().collect()
    }
}

/// FNV-1a: a stable cache file name per URL.
fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

fn cache_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("xiq/art")
}

/// `file:///a%20b.png` -> `/a b.png`.
pub fn file_url_path(url: &str) -> Option<PathBuf> {
    let raw = url.strip_prefix("file://")?;
    let b = raw.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Ok(v) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    Some(PathBuf::from(String::from_utf8_lossy(&out).into_owned()))
}

/// Fetch (if remote) and decode. Runs on the worker thread.
fn load(url: &str) -> Option<Image> {
    let path = if url.starts_with("file://") {
        file_url_path(url)?
    } else if url.starts_with("https://") || url.starts_with("http://") {
        let dir = cache_dir();
        let path = dir.join(format!("{:016x}", fnv(url)));
        if !path.exists() {
            std::fs::create_dir_all(&dir).ok()?;
            let tmp = path.with_extension("part");
            let ok = Command::new("curl")
                .args(["-sfL", "--max-time", "10", "-o"])
                .arg(&tmp)
                .arg(url)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !ok {
                let _ = std::fs::remove_file(&tmp);
                return None;
            }
            std::fs::rename(&tmp, &path).ok()?;
        }
        path
    } else {
        return None;
    };
    decode_file(&path)
}

fn decode_file(path: &Path) -> Option<Image> {
    decode(&std::fs::read(path).ok()?)
}

/// Decode JPEG or PNG (sniffed by magic bytes) to RGBA8.
pub fn decode(data: &[u8]) -> Option<Image> {
    if data.starts_with(&[0xFF, 0xD8]) {
        let opts = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut d = zune_jpeg::JpegDecoder::new_with_options(data, opts);
        let px = d.decode().ok()?;
        let (w, h) = d.dimensions()?;
        return (px.len() == w * h * 4).then_some(Image { w: w as u32, h: h as u32, rgba: px });
    }
    if data.starts_with(b"\x89PNG") {
        let opts = DecoderOptions::default().png_set_strip_to_8bit(true).png_set_add_alpha_channel(true);
        let mut d = zune_png::PngDecoder::new_with_options(data, opts);
        let px = d.decode_raw().ok()?;
        let (w, h) = d.get_dimensions()?;
        let rgba = match d.get_colorspace()? {
            ColorSpace::RGBA => px,
            ColorSpace::RGB => px.as_chunks::<3>().0.iter().flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
            ColorSpace::LumaA => px.as_chunks::<2>().0.iter().flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            ColorSpace::Luma => px.iter().flat_map(|&l| [l, l, l, 255]).collect(),
            _ => return None,
        };
        return (rgba.len() == w * h * 4).then_some(Image { w: w as u32, h: h as u32, rgba });
    }
    None
}

/// Scale `img` to a `size`×`size` square, cropping the longer side to the
/// center (QML `fillMode: PreserveAspectCrop`), as premultiplied ARGB ready
/// to blit. Area-averaging, so downscaled art stays smooth.
pub fn cover_square(img: &Image, size: u32) -> Vec<u32> {
    let side = img.w.min(img.h) as f32;
    let (cx, cy) = ((img.w as f32 - side) / 2.0, (img.h as f32 - side) / 2.0);
    let step = side / size as f32;
    let mut out = vec![0u32; (size * size) as usize];
    for dy in 0..size {
        let sy0 = cy + dy as f32 * step;
        let (y0, y1) = (sy0 as u32, ((sy0 + step).ceil() as u32).clamp(sy0 as u32 + 1, img.h));
        for dx in 0..size {
            let sx0 = cx + dx as f32 * step;
            let (x0, x1) = (sx0 as u32, ((sx0 + step).ceil() as u32).clamp(sx0 as u32 + 1, img.w));
            let mut acc = [0u32; 4];
            let mut n = 0u32;
            for y in y0..y1.min(img.h) {
                for x in x0..x1.min(img.w) {
                    let i = ((y * img.w + x) * 4) as usize;
                    for (c, sum) in acc.iter_mut().enumerate() {
                        *sum += img.rgba[i + c] as u32;
                    }
                    n += 1;
                }
            }
            let n = n.max(1);
            let rgba = [(acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8, (acc[3] / n) as u8];
            out[(dy * size + dx) as usize] = crate::ui::render::fb::premul(rgba);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_urls_are_percent_decoded() {
        assert_eq!(file_url_path("file:///home/a%20b/c.png").unwrap(), PathBuf::from("/home/a b/c.png"));
        assert!(file_url_path("https://x").is_none());
    }

    #[test]
    fn cover_crops_center_of_wide_image() {
        // 4x2: left 1 col red, middle 2 cols green, right 1 col blue.
        let mut rgba = Vec::new();
        for _ in 0..2 {
            for c in [[255, 0, 0, 255], [0, 255, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]] {
                rgba.extend(c);
            }
        }
        let px = cover_square(&Image { w: 4, h: 2, rgba }, 2);
        assert!(px.iter().all(|&p| p == 0xFF00_FF00), "only the green center remains: {px:x?}");
    }

    #[test]
    fn downscale_averages() {
        // 2x2 black/white checker -> 1 pixel mid gray.
        let rgba = [0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255].to_vec();
        let px = cover_square(&Image { w: 2, h: 2, rgba }, 1);
        let r = (px[0] >> 16) & 0xFF;
        assert!((120..=135).contains(&r), "{r}");
    }

    #[test]
    fn garbage_does_not_decode() {
        assert!(decode(b"not an image").is_none());
        assert!(decode(&[0xFF, 0xD8, 0, 0]).is_none());
    }
}
