//! Album art for the now-playing panel (NpContent.qml `IconImage`).
//!
//! MPRIS gives an `mpris:artUrl`: `https://…` (Spotify, browsers) or
//! `file://…` (mpv, local players). A worker thread fetches it — `https`
//! through the system `curl` into `~/.cache/xiq/art/`, so xiq links no TLS
//! stack — and decodes JPEG/PNG with the pure-Rust `zune` decoders. When a
//! picture is ready the worker writes a byte to a pipe whose read end joins
//! the main `poll()`, so the loop wakes only then.
//!
//! The lock screen fetches nothing: any program can say what is playing. It
//! shows what the bar, which goes on in the session, put into the cache.
//!
//! Only the newest request matters: a burst of track changes collapses to
//! the last URL. Scaling (cover-crop to the art square) is pure and tested.

use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;

/// A decoded picture, straight (non-premultiplied) RGBA8.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>,
}

/// The most a song's picture may take as a file, and to a side.
const MOST_BYTES: u64 = 10 << 20;
const MOST_SIDE: usize = 4096;

/// How long a loader that fetches nothing looks for what the bar fetches: a
/// little longer than that may take.
const LOOK: Duration = Duration::from_millis(500);
const LOOKS: u32 = 24;

/// Where a loader gets pictures from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The disk only.
    Disk,
    Web,
}

pub struct ArtLoader {
    tx: Sender<String>,
    done: Receiver<(String, Option<Image>)>,
    wake: OwnedFd,
}

impl ArtLoader {
    pub fn spawn(reach: Reach) -> Option<Self> {
        let mut fds = [0i32; 2];
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return None;
        }
        let (wake, wake_w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let (tx, rx) = channel::<String>();
        let (done_tx, done) = channel();
        std::thread::spawn(move || {
            while let Ok(url) = rx.recv() {
                let Some((url, img)) = newest(&rx, url, reach, &cache_dir()) else { break };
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

/// The picture of the newest address asked for; `None` once nobody asks any
/// more. Runs on the worker thread.
fn newest(rx: &Receiver<String>, mut url: String, reach: Reach, cache: &Path) -> Option<(String, Option<Image>)> {
    let mut looks = 0;
    loop {
        // Collapse a burst of requests to the newest.
        while let Ok(newer) = rx.try_recv() {
            (url, looks) = (newer, 0);
        }
        let Some(path) = file_of(&url, cache) else { return Some((url, None)) };
        if reach == Reach::Web && !path.exists() && !fetch(&url, &path) {
            return Some((url, None));
        }
        // (A local file is there or it is not.)
        if path.exists() || looks == LOOKS || url.starts_with("file://") {
            let img = decode_file(&path);
            return Some((url, img));
        }
        match rx.recv_timeout(LOOK) {
            Ok(newer) => (url, looks) = (newer, 0),
            Err(RecvTimeoutError::Timeout) => looks += 1,
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

/// The file an address's picture is in, or will be once fetched.
fn file_of(url: &str, cache: &Path) -> Option<PathBuf> {
    if url.starts_with("file://") {
        file_url_path(url)
    } else if url.starts_with("https://") || url.starts_with("http://") {
        Some(cache.join(format!("{:016x}", fnv(url))))
    } else {
        None
    }
}

/// What `curl` is told: the web only, also where it is sent on to, and no
/// more than a picture's worth.
fn curl_args(url: &str, to: &Path) -> Vec<std::ffi::OsString> {
    let most = MOST_BYTES.to_string();
    let mut args: Vec<std::ffi::OsString> = ["-sfL", "--globoff", "--proto", "=http,https", "--proto-redir", "=http,https"].map(Into::into).into();
    args.extend(["--max-redirs", "3", "--max-time", "10", "--max-filesize", &most, "-o"].map(Into::into));
    args.extend([to.into(), "--".into(), url.into()]);
    args
}

/// Puts what is at `url` into `path`: whether it did.
fn fetch(url: &str, path: &Path) -> bool {
    if path.parent().is_none_or(|dir| std::fs::create_dir_all(dir).is_err()) {
        return false;
    }
    let tmp = path.with_extension("part");
    let run = Command::new("curl").args(curl_args(url, &tmp)).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let done = run.is_ok_and(|s| s.success()) && std::fs::rename(&tmp, path).is_ok();
    if !done {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// A song's picture. Only a plain file of a sane size is read: a device or a
/// pipe would keep us reading.
fn decode_file(path: &Path) -> Option<Image> {
    let what = std::fs::metadata(path).ok()?;
    if !what.is_file() || what.len() > MOST_BYTES {
        return None;
    }
    decode_within(&std::fs::read(path).ok()?, MOST_SIDE)
}

/// Decode JPEG or PNG (sniffed by magic bytes) to RGBA8.
pub fn decode(data: &[u8]) -> Option<Image> {
    // (What the decoders take without being told.)
    decode_within(data, 1 << 14)
}

/// As [`decode`], for a picture of at most `side` pixels either way.
fn decode_within(data: &[u8], side: usize) -> Option<Image> {
    let opts = DecoderOptions::default().set_max_width(side).set_max_height(side);
    if data.starts_with(&[0xFF, 0xD8]) {
        let opts = opts.jpeg_set_out_colorspace(ColorSpace::RGBA);
        let mut d = zune_jpeg::JpegDecoder::new_with_options(data, opts);
        let px = d.decode().ok()?;
        let (w, h) = d.dimensions()?;
        return (px.len() == w * h * 4).then_some(Image { w: w as u32, h: h as u32, rgba: px });
    }
    if data.starts_with(b"\x89PNG") {
        let opts = opts.png_set_strip_to_8bit(true).png_set_add_alpha_channel(true);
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

    /// A grey PNG, its rows stored as they are.
    fn png(w: u32, h: u32) -> Vec<u8> {
        fn crc(bytes: &[u8]) -> u32 {
            !bytes.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ u32::from(b), |c, _| if c & 1 == 1 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }))
        }
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |name: &[u8], data: &[u8]| {
            let body = [name, data].concat();
            out.extend((data.len() as u32).to_be_bytes());
            out.extend(&body);
            out.extend(crc(&body).to_be_bytes());
        };
        chunk(b"IHDR", &[&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 0, 0, 0, 0]].concat());
        let rows = vec![0u8; ((w + 1) * h) as usize];
        let (a, b) = rows.iter().fold((1u32, 0u32), |(a, b), &x| ((a + u32::from(x)) % 65521, (b + a + u32::from(x)) % 65521));
        let mut z = vec![0x78, 1];
        for (i, part) in rows.chunks(0xFFFF).enumerate() {
            z.push(u8::from((i + 1) * 0xFFFF >= rows.len()));
            z.extend((part.len() as u16).to_le_bytes());
            z.extend((!(part.len() as u16)).to_le_bytes());
            z.extend(part);
        }
        z.extend((b << 16 | a).to_be_bytes());
        chunk(b"IDAT", &z);
        chunk(b"IEND", &[]);
        out
    }

    #[test]
    fn accepts_a_picture_as_large_as_a_songs_may_be() {
        let img = decode_within(&png(MOST_SIDE as u32, 2), MOST_SIDE).expect("decodes");
        assert_eq!((img.w, img.h), (MOST_SIDE as u32, 2));
    }

    #[test]
    fn rejects_a_picture_larger_than_a_songs_may_be() {
        let wide = png(MOST_SIDE as u32 + 1, 2);
        assert!(decode_within(&wide, MOST_SIDE).is_none());
        // A wallpaper may be.
        assert!(decode(&wide).is_some());
    }

    /// A folder that goes with the test.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("xiq-art-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn accepts_a_plain_file() {
        let dir = Folder::new("plain");
        let path = dir.0.join("a.png");
        std::fs::write(&path, png(3, 2)).unwrap();
        assert!(decode_file(&path).is_some());
    }

    #[test]
    fn rejects_a_device_and_a_file_of_any_size() {
        assert!(decode_file(Path::new("/dev/zero")).is_none());
        let dir = Folder::new("large");
        let path = dir.0.join("a.png");
        std::fs::write(&path, png(3, 2)).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_len(MOST_BYTES + 1).unwrap();
        assert!(decode_file(&path).is_none());
    }

    #[test]
    fn the_locks_loader_shows_what_the_bar_fetched_and_fetches_nothing() {
        let dir = Folder::new("disk");
        let url = "https://nowhere.invalid/art";
        let (tx, rx) = channel();
        std::fs::write(file_of(url, &dir.0).unwrap(), png(3, 2)).unwrap();
        let (_, img) = newest(&rx, url.into(), Reach::Disk, &dir.0).expect("an answer");
        assert_eq!(img.map(|i| (i.w, i.h)), Some((3, 2)));

        // Not there: it looks again until nobody asks, and writes nothing.
        drop(tx);
        assert!(newest(&rx, "https://nowhere.invalid/other".into(), Reach::Disk, &dir.0).is_none());
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1);
    }

    #[test]
    fn curl_goes_nowhere_but_the_web_and_stops_at_a_size() {
        let args = curl_args("https://a/b", Path::new("/c"));
        let args: Vec<&str> = args.iter().map(|a| a.to_str().unwrap()).collect();
        let after = |flag: &str| args[args.iter().position(|a| *a == flag).unwrap() + 1];
        assert_eq!((after("--proto"), after("--proto-redir")), ("=http,https", "=http,https"));
        assert_eq!((after("--max-filesize"), after("--")), ("10485760", "https://a/b"));
    }

    #[test]
    fn only_the_web_and_files_have_a_picture() {
        let cache = Path::new("/cache");
        assert!(file_of("https://a/b", cache).unwrap().starts_with(cache));
        assert_eq!(file_of("file:///b.png", cache).unwrap(), Path::new("/b.png"));
        assert!(file_of("ftp://a/b", cache).is_none() && file_of("/etc/passwd", cache).is_none());
    }

    #[test]
    fn garbage_does_not_decode() {
        assert!(decode(b"not an image").is_none());
        assert!(decode(&[0xFF, 0xD8, 0, 0]).is_none());
    }
}
