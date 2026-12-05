//! The XCursor file format, as cursor themes are shipped in: a table of
//! contents, then pictures in premultiplied ARGB, each for a nominal size,
//! several of one size for an animated cursor. Pure.

/// The widest or highest picture taken.
const MOST_SIDE: u32 = 256;
/// More entries than any file has.
const MOST_ENTRIES: u32 = 4096;
const IMAGE: u32 = 0xfffd_0002;
const FILE_HEADER: usize = 16;
const IMAGE_HEADER: usize = 36;

/// One picture of a cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: i32,
    pub height: i32,
    /// The pixel that points, within the picture.
    pub hot: (i32, i32),
    /// Premultiplied ARGB, row after row.
    pub pixels: Vec<u32>,
}

fn word(file: &[u8], at: usize) -> Option<u32> {
    let bytes = file.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(bytes.try_into().ok()?))
}

/// The picture of `file` for the nominal size nearest `wanted`, the larger of
/// two as near; of an animation the first. `None` for what is no such file.
pub fn read(file: &[u8], wanted: u32) -> Option<Picture> {
    if file.get(..4)? != b"Xcur" {
        return None;
    }
    let header = word(file, 4)? as usize;
    let entries = word(file, 12)?.min(MOST_ENTRIES) as usize;
    let mut best: Option<(u32, u32, usize)> = None;
    for entry in 0..entries {
        let at = header.max(FILE_HEADER).checked_add(entry * 12)?;
        let (kind, size) = (word(file, at)?, word(file, at + 4)?);
        let position = word(file, at + 8)? as usize;
        let off = size.abs_diff(wanted);
        let nearer = best.is_none_or(|(was, had, _)| off < was || (off == was && size > had));
        if kind == IMAGE && nearer {
            best = Some((off, size, position));
        }
    }
    picture(file, best?.2)
}

fn picture(file: &[u8], at: usize) -> Option<Picture> {
    let field = |n: usize| word(file, at.checked_add(n * 4)?);
    if field(1)? != IMAGE {
        return None;
    }
    let (width, height) = (field(4)?, field(5)?);
    let sides = 1..=MOST_SIDE;
    if !sides.contains(&width) || !sides.contains(&height) {
        return None;
    }
    let hot = (field(6)?.min(width - 1), field(7)?.min(height - 1));
    let start = at.checked_add((field(0)? as usize).max(IMAGE_HEADER))?;
    let length = (width * height) as usize * 4;
    let bytes = file.get(start..start.checked_add(length)?)?;
    let pixels = bytes.as_chunks::<4>().0.iter();
    Some(Picture {
        width: width as i32,
        height: height as i32,
        hot: (hot.0 as i32, hot.1 as i32),
        pixels: pixels.map(|p| u32::from_le_bytes(*p)).collect(),
    })
}

#[cfg(test)]
mod tests;
