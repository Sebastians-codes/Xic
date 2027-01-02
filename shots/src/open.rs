//! Pictures of every kind that is not a PNG: `ffmpeg` reads them, and writes the one that photos are
//! saved as.

use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::pixels::Pixels;

/// The picture in a file, or why there is none.
pub fn picture(path: &Path) -> Result<Pixels, String> {
    let bytes = std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()))?;
    if is_png(&bytes) {
        return Pixels::of_png(bytes).ok_or_else(|| "This PNG is damaged".to_owned());
    }
    let asked = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-protocol_whitelist", "file,pipe", "-i"])
        // a name that begins with a dash or has a colon in it is still a file's
        .arg(format!("file:{}", path.to_string_lossy()))
        .args(["-frames:v", "1", "-c:v", "pam", "-pix_fmt", "rgba", "-f", "image2pipe", "pipe:1"])
        .output();
    match asked {
        Ok(done) => {
            of_pam(&done.stdout).ok_or_else(|| "This is no picture that can be read".to_owned())
        }
        Err(why) if why.kind() == io::ErrorKind::NotFound => {
            Err("Only PNGs can be read here: ffmpeg, which reads all others, is not there".into())
        }
        Err(why) => Err(format!("ffmpeg: {why}")),
    }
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

/// The file of a picture as photos are saved.
pub fn jpeg(picture: &Pixels) -> io::Result<Vec<u8>> {
    let size = format!("{}x{}", picture.w, picture.h);
    let mut made = Command::new("ffmpeg")
        .args(["-v", "error", "-f", "rawvideo", "-pix_fmt", "rgb24", "-s", &size, "-i", "pipe:0"])
        .args(["-frames:v", "1", "-c:v", "mjpeg", "-q:v", "2", "-pix_fmt", "yuvj444p"])
        .args(["-f", "image2pipe", "pipe:1"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let bytes: Vec<u8> = picture
        .of
        .iter()
        .flat_map(|pixel| {
            let [_, r, g, b] = pixel.to_be_bytes();
            [r, g, b]
        })
        .collect();
    let mut input = made.stdin.take();
    // it may begin to write before it has read all of it
    let feeder = std::thread::spawn(move || input.as_mut().map(|input| input.write_all(&bytes)));
    let done = made.wait_with_output()?;
    let _ = feeder.join();
    match done.status.success() && done.stdout.starts_with(&[0xff, 0xd8]) {
        true => Ok(done.stdout),
        false => Err(io::Error::other("ffmpeg could not write it")),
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

    /// Where there is no ffmpeg there is nothing to test.
    #[test]
    fn a_photo_is_written_and_read() {
        let photo = Pixels { w: 32, h: 16, of: vec![word([200, 120, 40], 255); 32 * 16] };
        let Ok(bytes) = jpeg(&photo) else { return };
        let path = std::env::temp_dir().join(format!("shots-photo-{}.jpg", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let read = picture(&path);
        std::fs::remove_file(&path).unwrap();
        let read = read.unwrap();
        assert_eq!((read.w, read.h), (32, 16));
        let [alpha, r, g, b] = read.of[100].to_be_bytes();
        assert!(alpha == 255 && r.abs_diff(200) < 6 && g.abs_diff(120) < 6 && b.abs_diff(40) < 6);
    }
}
