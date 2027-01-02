//! How large a photo is, from the first bytes of its file: ffprobe says it too, but takes as long
//! as reading the picture does.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use super::front::Front;
use super::kind::Format;
use super::media::Look;

/// More parts than any real file has before its picture.
const PARTS: usize = 1000;

/// `None` for whatever isn't plain: ffprobe is asked then.
pub fn look(path: &Path, format: Format) -> Option<Look> {
    let file = || File::open(path).ok().map(BufReader::new);
    let (width, height) = match format {
        Format::Jpeg => jpeg(&mut file()?)?,
        Format::Png => png(&mut file()?)?,
        Format::Shots => Front::of(path)?.size,
        _ => return None,
    };
    let whole = width > 0 && height > 0;
    whole.then(|| Look {
        width: f64::from(width),
        height: f64::from(height),
        rate: None,
        tiles: None,
    })
}

fn take<const N: usize>(file: &mut impl Read) -> Option<[u8; N]> {
    let mut bytes = [0; N];
    file.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn jpeg(file: &mut BufReader<File>) -> Option<(u32, u32)> {
    if take::<2>(file)? != [0xff, 0xd8] {
        return None;
    }
    let mut lies = false;
    for _ in 0..PARTS {
        let [0xff, mut marker] = take::<2>(file)? else { return None };
        while marker == 0xff {
            [marker] = take(file)?;
        }
        let long = usize::from(u16::from_be_bytes(take(file)?)).checked_sub(2)?;
        match marker {
            // the tables among them, and what stands without a length
            0xc4 | 0xc8 | 0xcc => file.seek_relative(long as i64).ok()?,
            0xc0..=0xcf => {
                let [_, high, h, wide, w] = take(file)?;
                let (width, height) =
                    (u16::from_be_bytes([wide, w]), u16::from_be_bytes([high, h]));
                let (width, height) = (u32::from(width), u32::from(height));
                return Some(if lies { (height, width) } else { (width, height) });
            }
            0x01 | 0xd0..=0xda => return None,
            0xe0 | 0xe1 => {
                let mut part = vec![0; long];
                file.read_exact(&mut part).ok()?;
                if let Some(exif) = part.strip_prefix(b"Exif\0\0") {
                    lies = matches!(turn(exif), Some(5..=8));
                } else if part.starts_with(b"JFIF\0") && part.get(8..10)? != part.get(10..12)? {
                    // its pixels aren't square
                    return None;
                }
            }
            _ => file.seek_relative(long as i64).ok()?,
        }
    }
    None
}

/// How a photo is to be turned, as EXIF counts it: from 5 on it lies on its side.
fn turn(exif: &[u8]) -> Option<u16> {
    let big = match exif.get(..4)? {
        b"MM\0*" => true,
        b"II*\0" => false,
        _ => return None,
    };
    let short = |at: usize| {
        let bytes = exif.get(at..at.checked_add(2)?)?.try_into().ok()?;
        Some(if big { u16::from_be_bytes(bytes) } else { u16::from_le_bytes(bytes) })
    };
    let bytes = exif.get(4..8)?.try_into().ok()?;
    let first = if big { u32::from_be_bytes(bytes) } else { u32::from_le_bytes(bytes) } as usize;
    let entries = (0..usize::from(short(first)?)).map(|n| first + 2 + n * 12);
    let orientation = entries.into_iter().find(|&at| short(at) == Some(0x0112))?;
    short(orientation + 8)
}

fn png(file: &mut BufReader<File>) -> Option<(u32, u32)> {
    if take::<8>(file)? != *b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut size = None;
    for _ in 0..PARTS {
        let long = u32::from_be_bytes(take(file)?);
        // each part ends with its checksum
        let mut rest = i64::from(long) + 4;
        match &take::<4>(file)? {
            b"IHDR" => {
                size = Some((u32::from_be_bytes(take(file)?), u32::from_be_bytes(take(file)?)));
                rest -= 8;
            }
            b"IDAT" => return size,
            b"eXIf" => return None,
            b"pHYs" => {
                if take::<4>(file)? != take::<4>(file)? {
                    return None;
                }
                rest -= 8;
            }
            _ => {}
        }
        file.seek_relative(rest).ok()?;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::super::media;
    use super::*;
    use qxtui::core::Cancel;

    fn exif(big: bool, turn: u8) -> Vec<u8> {
        let head: &[u8] = if big { b"MM\0*\0\0\0\x08\0\x01" } else { b"II*\0\x08\0\0\0\x01\0" };
        let entry = if big {
            [1, 0x12, 0, 3, 0, 0, 0, 1, 0, turn, 0, 0]
        } else {
            [0x12, 1, 3, 0, 1, 0, 0, 0, turn, 0, 0, 0]
        };
        let mut part = [b"Exif\0\0", head, &entry, &[0; 4]].concat();
        let long = (part.len() as u16 + 2).to_be_bytes();
        part.splice(0..0, [0xff, 0xe1, long[0], long[1]]);
        part
    }

    #[test]
    fn a_header_says_what_ffprobe_says() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/header");
        _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let make = |name: &str, more: &[&str]| {
            let path = folder.join(name);
            let mut command = Command::new("ffmpeg");
            command.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=90x40"]);
            command.args(["-frames:v", "1"]).args(more);
            assert!(command.arg(&path).status().unwrap().success());
            path
        };
        let probed = |path: &Path, format| {
            media::ask_ffprobe(path, format, &Cancel::default()).unwrap().picture
        };
        let same = |path: &Path, format, size: (f64, f64)| {
            let found = look(path, format).expect("a size");
            assert_eq!((found.width, found.height), size, "{path:?}");
            assert_eq!(Some(found), probed(path, format), "{path:?}");
        };
        let photo = make("photo.jpg", &[]);
        same(&photo, Format::Jpeg, (90.0, 40.0));
        same(&make("drawing.png", &[]), Format::Png, (90.0, 40.0));

        let plain = fs::read(&photo).unwrap();
        for (big, turn) in [(true, 6), (false, 6), (false, 8), (true, 3), (false, 1)] {
            let path = folder.join(format!("turned-{big}-{turn}.jpg"));
            fs::write(&path, [&plain[..2], &exif(big, turn), &plain[2..]].concat()).unwrap();
            let size = if turn > 4 { (40.0, 90.0) } else { (90.0, 40.0) };
            same(&path, Format::Jpeg, size);
        }

        // what isn't plain is left to ffprobe
        let oblong = make("oblong.jpg", &["-vf", "setsar=2"]);
        assert_eq!(look(&oblong, Format::Jpeg), None);
        assert_eq!(probed(&oblong, Format::Jpeg).map(|look| look.width), Some(180.0));
        assert_eq!(look(&make("oblong.png", &["-vf", "setsar=2"]), Format::Png), None);
    }

    #[test]
    fn a_broken_header_has_no_size() {
        let folder =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders/broken-header");
        _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let photo =
            [&[0xff, 0xd8][..], &exif(true, 6), b"\xff\xc0\0\x0b\x08\0\x28\0\x5a\x01"].concat();
        let drawing =
            b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x5a\0\0\0\x28\x08\x02\0\0\0....\0\0\0\x01IDAT";
        let path = folder.join("cut");
        for (whole, format) in [(&photo[..], Format::Jpeg), (&drawing[..], Format::Png)] {
            fs::write(&path, whole).unwrap();
            assert!(look(&path, format).is_some());
            for end in 0..whole.len() - 1 {
                fs::write(&path, &whole[..end]).unwrap();
                assert_eq!(look(&path, format), None, "{end}");
            }
            for at in 0..whole.len() {
                let mut bent = whole.to_vec();
                bent[at] = 0xff;
                fs::write(&path, &bent).unwrap();
                _ = look(&path, format);
            }
        }
    }
}
