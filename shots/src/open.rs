//! Pictures of every kind that is not a PNG: `ffmpeg` reads them, and writes those that photos are
//! saved as. And the files of what was worked on, with all its layers.

use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

use crate::about::lies;
use crate::base::Base;
use crate::history::Doc;
use crate::letters::Letters;
use crate::pixels::Pixels;
use crate::scene::finished;
use crate::work::{self, Work};

/// The endings of photos: what is made of one is saved as one, and is no file of many times its size.
const PHOTOS: [&str; 7] = ["jpg", "jpeg", "heic", "heif", "avif", "webp", "jxl"];

/// What is in a file, or why there is nothing: a picture, or one with all that was done to it.
pub fn work(path: &Path) -> Result<Work, String> {
    let bytes = std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()))?;
    if work::is_one(&bytes) {
        return Work::read(&bytes, of_bytes);
    }
    let picture = match is_png(&bytes) {
        true => of_png(bytes.clone())?,
        // a name that begins with a dash or has a colon in it is still a file's
        false => read(&["-i", &format!("file:{}", path.to_string_lossy())], Vec::new())?,
    };
    let ending = path.extension().map(|ending| ending.to_string_lossy().to_lowercase());
    let is_photo = ending.is_some_and(|ending| PHOTOS.contains(&&*ending));
    Ok(Base::read(picture, bytes, is_photo).into())
}

/// The same as one picture, whatever it is made of.
pub fn base(path: &Path) -> Result<Arc<Base>, String> {
    let work = work(path)?;
    if work.doc == Doc::default() {
        return Ok(work.base);
    }
    Ok(Arc::new(Base::new(finished(&work.base, &work.doc, Letters::find().as_ref()))))
}

/// The picture of a file that lies in another one, or in none.
pub fn of_bytes(bytes: Vec<u8>) -> Result<Base, String> {
    let picture = match () {
        () if is_png(&bytes) => of_png(bytes.clone())?,
        () if bytes.starts_with(&[0xff, 0xd8]) => {
            read(&["-f", "jpeg_pipe", "-i", "pipe:0"], bytes.clone())?
        }
        () if bytes.starts_with(b"RIFF") => {
            read(&["-f", "webp_pipe", "-i", "pipe:0"], bytes.clone())?
        }
        () => return Err(UNKNOWN.into()),
    };
    Ok(Base::read(picture, bytes, false))
}

const UNKNOWN: &str = "This is no picture that can be read";

fn of_png(bytes: Vec<u8>) -> Result<Pixels, String> {
    // ffmpeg sets all others upright by itself
    let way = lies(&bytes);
    let of = Pixels::of_png(bytes).ok_or_else(|| "This PNG is damaged".to_owned())?;
    Ok(of.upright(way))
}

/// What `ffmpeg` makes of a picture that is given to it as it is told to.
fn read(from: &[&str], given: Vec<u8>) -> Result<Pixels, String> {
    let mut ask = Command::new("ffmpeg");
    ask.args(["-v", "error", "-protocol_whitelist", "file,pipe"]).args(from);
    ask.args(["-frames:v", "1", "-c:v", "pam", "-pix_fmt", "rgba", "-f", "image2pipe", "pipe:1"]);
    match run(&mut ask, given) {
        Ok(made) => of_pam(&made).ok_or_else(|| UNKNOWN.to_owned()),
        Err(why) if why.kind() == io::ErrorKind::NotFound => {
            Err("Only PNGs can be read here: ffmpeg, which reads all others, is not there".into())
        }
        Err(why) => Err(format!("ffmpeg: {why}")),
    }
}

/// Runs a program on some bytes, and answers what it says to them.
fn run(program: &mut Command, given: Vec<u8>) -> io::Result<Vec<u8>> {
    let mut made =
        program.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
    let mut input = made.stdin.take();
    // it may begin to write before it has read all of it
    let feeder = std::thread::spawn(move || input.as_mut().map(|input| input.write_all(&given)));
    let done = made.wait_with_output()?;
    let _ = feeder.join();
    Ok(done.stdout)
}

pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x89PNG\r\n\x1a\n")
}

/// The pixels of a PAM of four bytes each, which is a few lines of text and then those.
fn of_pam(bytes: &[u8]) -> Option<Pixels> {
    let mark = b"ENDHDR\n";
    let end = bytes.windows(mark.len()).take(400).position(|part| part == mark)? + mark.len();
    let head = std::str::from_utf8(&bytes[..end]).ok()?;
    let of = |name: &str| -> Option<usize> {
        head.lines().find_map(|line| line.strip_prefix(name)?.trim().parse().ok())
    };
    let (w, h) = (of("WIDTH ")?, of("HEIGHT ")?);
    if of("DEPTH ")? != 4 || w == 0 || h == 0 {
        return None;
    }
    let (pixels, _) = bytes[end..].as_chunks::<4>();
    let word = |&[r, g, b, a]: &[u8; 4]| u32::from_be_bytes([a, r, g, b]);
    let of = pixels.get(..w.checked_mul(h)?)?.iter().map(word).collect();
    Some(Pixels { w, h, of })
}

/// Has `ffmpeg` write a picture of which it is given so many bytes for each pixel.
fn write<const N: usize>(
    picture: &Pixels,
    kind: &str,
    of: impl Fn(u32) -> [u8; N],
    how: &[&str],
) -> io::Result<Vec<u8>> {
    let size = format!("{}x{}", picture.w, picture.h);
    let bytes = picture.of.iter().flat_map(|pixel| of(*pixel)).collect();
    let mut ask = Command::new("ffmpeg");
    ask.args(["-v", "error", "-f", "rawvideo", "-pix_fmt", kind, "-s", &size, "-i", "pipe:0"]);
    ask.args(["-frames:v", "1"]).args(how).args(["-f", "image2pipe", "pipe:1"]);
    run(&mut ask, bytes).map_err(|why| match why.kind() {
        io::ErrorKind::NotFound => io::Error::other("ffmpeg, which writes photos, is not there"),
        _ => why,
    })
}

/// The file of a picture as most photos are saved, as good as `quality` says, which is 100 at most.
/// What can be seen through lies on white.
pub fn jpeg(picture: &Pixels, quality: i16) -> io::Result<Vec<u8>> {
    let quality = f32::from(quality.clamp(1, 100));
    // the same number means as much as in other programs
    let rough = if quality < 50.0 { 50.0 / quality } else { 2.0 - quality / 50.0 };
    let step = (rough * 10.0).round().clamp(1.0, 31.0).to_string();
    let colours = if quality < 80.0 { "yuvj420p" } else { "yuvj444p" };
    let on_white = |pixel: u32| {
        let [alpha, rgb @ ..] = pixel.to_be_bytes().map(u32::from);
        rgb.map(|part| ((part * alpha + 255 * (255 - alpha) + 127) / 255) as u8)
    };
    let how = ["-c:v", "mjpeg", "-qmin", "1", "-q:v", &step, "-pix_fmt", colours];
    let made = write(picture, "rgb24", on_white, &how)?;
    match made.starts_with(&[0xff, 0xd8]) {
        true => Ok(made),
        false => Err(io::Error::other("ffmpeg could not write it")),
    }
}

/// The same as a WebP, in which one can see through. With a quality of 100 nothing is lost.
pub fn webp(picture: &Pixels, quality: i16) -> io::Result<Vec<u8>> {
    let is_clear = picture.of.iter().any(|pixel| pixel >> 24 < 255);
    let much = quality.clamp(1, 100).to_string();
    let how: &[&str] = match quality >= 100 {
        true => &["-lossless", "1", "-pix_fmt", "bgra"],
        false if is_clear => &["-quality", &much, "-pix_fmt", "yuva420p"],
        false => &["-quality", &much, "-pix_fmt", "yuv420p"],
    };
    let all = [&["-c:v", "libwebp"], how].concat();
    let made = write(picture, "bgra", u32::to_le_bytes, &all)?;
    match made.starts_with(b"RIFF") {
        true => Ok(made),
        false => Err(io::Error::other("ffmpeg could not write a WebP")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::word;

    #[test]
    fn a_pam_is_read_and_half_of_one_is_not() {
        let head = "P7\nWIDTH 2\nHEIGHT 1\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n";
        let bytes = [head.as_bytes(), &[1, 2, 3, 255, 9, 8, 7, 128]].concat();
        let picture = of_pam(&bytes).unwrap();
        assert_eq!((picture.w, picture.h), (2, 1));
        assert_eq!(picture.of, [word([1, 2, 3], 255), word([9, 8, 7], 128)]);
        assert!(of_pam(&bytes[..bytes.len() - 1]).is_none() && of_pam(b"no").is_none());
    }

    fn picture(w: usize, h: usize, color: u32) -> Pixels {
        Pixels { w, h, of: vec![color; w * h] }
    }

    fn is_near(a: u32, b: u32) -> bool {
        a.to_be_bytes().iter().zip(b.to_be_bytes()).all(|(a, b)| a.abs_diff(b) < 7)
    }

    #[test]
    fn a_png_that_lies_on_its_side_is_set_upright_as_by_ffmpeg() {
        let of = (0..6).map(|at| word([at * 40, 9, 200 - at * 30], 255)).collect();
        let plain = Pixels { w: 3, h: 2, of };
        let png = plain.png().unwrap();
        for way in 1..=9u8 {
            let mut lies = Vec::new();
            png::chunk(b"eXIf", &mut lies, |out| {
                out.extend(b"MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0");
                out.extend([way, 0, 0, 0, 0, 0, 0]);
            });
            let bytes = [&png[..33], &lies, &png[33..]].concat();
            let upright = of_png(bytes.clone()).unwrap();
            assert_eq!(upright == plain, !(2..9).contains(&way), "{way}");
            let Ok(by) = read(&["-f", "png_pipe", "-i", "pipe:0"], bytes) else { return };
            assert!(by == upright, "{way}: {by:?} {upright:?}");
        }
    }

    /// Where there is no ffmpeg there is nothing to test.
    #[test]
    fn a_photo_is_written_and_read() {
        let sand = word([200, 120, 40], 255);
        let Ok(bytes) = jpeg(&picture(32, 16, sand), 92) else { return };
        let path = std::env::temp_dir().join(format!("shots-photo-{}.jpg", std::process::id()));
        std::fs::write(&path, &bytes).unwrap();
        let read = work(&path);
        std::fs::remove_file(&path).unwrap();
        for base in [read.unwrap().base, Arc::new(of_bytes(bytes).unwrap())] {
            let (read, _) = base.whole();
            assert_eq!((read.w, read.h), (32, 16));
            assert!(is_near(read.of[100], sand), "{:x}", read.of[100]);
        }
        assert!(of_bytes(b"RIFF is no picture".to_vec()).is_err() && of_bytes(vec![1]).is_err());
    }

    #[test]
    fn what_can_be_seen_through_is_so_in_a_webp_and_white_in_a_jpeg() {
        let half = word([0, 0, 200], 128);
        let of = picture(32, 16, half);
        let Ok(bytes) = jpeg(&of, 92) else { return };
        let read = |bytes| of_bytes(bytes).unwrap().whole().0.of[100];
        assert!(is_near(read(bytes), word([127, 127, 227], 255)));
        assert!(is_near(read(webp(&of, 90).unwrap()), half));
        assert_eq!(read(webp(&of, 100).unwrap()), half, "nothing is lost");
    }

    #[test]
    fn a_better_one_is_larger() {
        let of = (0..128 * 128).map(|nth: u32| word([(nth * nth % 251) as u8; 3], 255)).collect();
        let of = Pixels { w: 128, h: 128, of };
        for write in [jpeg, webp] {
            let sizes = [20, 60, 90].map(|quality| write(&of, quality).map(|of| of.len()));
            let [Ok(a), Ok(b), Ok(c)] = sizes else { return };
            assert!(a < b && b < c, "{a} {b} {c}");
        }
    }
}
