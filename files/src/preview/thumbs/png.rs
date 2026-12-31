//! The words a PNG carries beside its picture: the thumbnail cache keeps in them what the
//! picture is of.

use qxtui::Size;

const START: &[u8] = b"\x89PNG\r\n\x1a\n";
/// The mark, then the header's length, name, thirteen bytes and check.
const HEADER: usize = 8 + 25;

/// One clear pixel: what stands for a file no picture can be made of.
pub const DOT: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\
\0\0\0\rIDATx\x9cc\xf8\xff\xff?\x03\0\x08\xfc\x02\xfe\xa7\x9a\xa0\xa0\0\0\0\0IEND\xaeB`\x82";

pub fn size(png: &[u8]) -> Option<Size> {
    if !png.starts_with(START) || png.get(12..16)? != b"IHDR" {
        return None;
    }
    let side = |at: usize| {
        let side = i32::try_from(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?)).ok()?;
        (side > 0).then_some(side)
    };
    Some(Size::new(side(16)?, side(20)?))
}

/// What the PNG says under `key`.
pub fn mark<'a>(png: &'a [u8], key: &str) -> Option<&'a [u8]> {
    let mut rest = png.strip_prefix(START)?;
    loop {
        let length = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        let name = rest.get(4..8)?;
        let body = rest.get(8..8usize.checked_add(length)?)?;
        if name == b"tEXt"
            && let Some(value) = body.strip_prefix(key.as_bytes())
            && let Some(value) = value.strip_prefix(b"\0")
        {
            return Some(value);
        }
        rest = rest.get(length + 12..)?;
    }
}

/// The PNG with `marks` in it; `None` when it is no PNG. What a camera wrote is left out: its
/// picture is upright here, and whoever reads there how it was held would turn it again.
pub fn marked(png: &[u8], marks: &[(&str, String)]) -> Option<Vec<u8>> {
    size(png)?;
    let (header, rest) = png.split_at_checked(HEADER)?;
    let mut out = Vec::with_capacity(png.len() + marks.len() * 64);
    out.extend_from_slice(header);
    for (key, value) in marks {
        let length = u32::try_from(key.len() + 1 + value.len()).ok()?;
        out.extend_from_slice(&length.to_be_bytes());
        let from = out.len();
        out.extend_from_slice(b"tEXt");
        out.extend_from_slice(key.as_bytes());
        out.push(0);
        out.extend_from_slice(value.as_bytes());
        let check = check(&out[from..]);
        out.extend_from_slice(&check.to_be_bytes());
    }
    let mut rest = rest;
    while let Some(part) = part(rest) {
        let (part, after) = rest.split_at(part);
        if part.get(4..8) != Some(b"eXIf") {
            out.extend_from_slice(part);
        }
        rest = after;
    }
    // of one that is cut off, what there is
    out.extend_from_slice(rest);
    Some(out)
}

/// How long the part is that a PNG goes on with.
fn part(png: &[u8]) -> Option<usize> {
    let length = u32::from_be_bytes(png.get(..4)?.try_into().ok()?) as usize;
    let whole = length.checked_add(12)?;
    (whole <= png.len()).then_some(whole)
}

/// The CRC-32 at the end of each part of a PNG.
fn check(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |mut crc, &byte| {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { crc >> 1 ^ 0xedb8_8320 } else { crc >> 1 };
        }
        crc
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_check_of_a_known_part() {
        assert_eq!(check(b"IEND"), 0xae42_6082);
        assert_eq!(check(&DOT[12..29]), u32::from_be_bytes(DOT[29..33].try_into().unwrap()));
    }

    #[test]
    fn marks_are_found_again() {
        let marks = [("Thumb::URI", "file:///a".to_owned()), ("Thumb::MTime", "12".to_owned())];
        let png = marked(DOT, &marks).unwrap();
        assert_eq!(size(&png), Some(Size::new(1, 1)));
        assert_eq!(mark(&png, "Thumb::URI"), Some(&b"file:///a"[..]));
        assert_eq!(mark(&png, "Thumb::MTime"), Some(&b"12"[..]));
        assert_eq!(mark(&png, "Thumb"), None);
        assert_eq!(mark(DOT, "Thumb::URI"), None);
    }

    #[test]
    fn what_a_camera_wrote_is_left_out() {
        let (header, rest) = DOT.split_at(HEADER);
        let held = [&b"\0\0\0\x04eXIfII*\0"[..], &check(b"eXIfII*\0").to_be_bytes()].concat();
        assert_eq!(marked(&[header, &held, rest].concat(), &[]).unwrap(), DOT);
    }

    #[test]
    fn a_cut_or_lying_file_ends_the_search() {
        let png = marked(DOT, &[("Thumb::MTime", "12".to_owned())]).unwrap();
        for cut in 0..png.len() {
            _ = mark(&png[..cut], "Other");
            _ = marked(&png[..cut], &[]);
        }
        let mut lying = png;
        lying[33..37].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(mark(&lying, "Other"), None);
        assert_eq!(size(b"GIF89a"), None);
    }
}
