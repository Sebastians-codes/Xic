//! A screenshot as a PNG file: its rows filtered so that they pack well
//! (here), packed (`deflate`) and wrapped with their checksums. Pure; written
//! from RFC 1951 and the PNG specification, made to be fast on what screens
//! show. Reading PNGs is not here: what does that has a decoder of its own.

#![forbid(unsafe_code)]

mod deflate;

#[cfg(test)]
mod tests;

/// Appends one row of a picture, its pixels as `width` words of XRGB or, if
/// `clear`, premultiplied ARGB, as the bytes a PNG has.
fn row(words: &[u32], clear: bool, into: &mut Vec<u8>) {
    for &word in words {
        let [b, g, r, a] = word.to_le_bytes();
        match (clear, a) {
            (false, _) => into.extend([r, g, b]),
            (true, 255) => into.extend([r, g, b, a]),
            (true, 0) => into.extend([0; 4]),
            // A PNG's colours are not multiplied with how opaque they are.
            (true, a) => {
                let whole = |v: u8| {
                    let whole = (u32::from(v) * 255 + u32::from(a) / 2) / u32::from(a);
                    whole.min(255) as u8
                };
                into.extend([whole(r), whole(g), whole(b), a]);
            }
        }
    }
}

/// How a row may be told: as it is, or as what it differs by from a guess.
const FILTERS: [u8; 4] = [0, 1, 2, 4];

fn paeth(left: u8, up: u8, corner: u8) -> u8 {
    let [a, b, c] = [left, up, corner].map(i16::from);
    let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
    if pa <= pb && pa <= pc {
        left
    } else if pb <= pc {
        up
    } else {
        corner
    }
}

/// `row` told by `filter`, the one above it being `above`; `step` bytes make a
/// pixel.
fn filtered(filter: u8, row: &[u8], above: &[u8], step: usize, into: &mut [u8]) {
    let (first, rest) = into.split_at_mut(step);
    let (rows, ups) = (row.iter().zip(above), &above[step..]);
    let lefts = &row[..row.len() - step];
    for (out, (&v, &up)) in first.iter_mut().zip(rows) {
        *out = v.wrapping_sub(if filter == 2 || filter == 4 { up } else { 0 });
    }
    let here = row[step..].iter().zip(lefts).zip(ups.iter().zip(above));
    let each = rest.iter_mut().zip(here);
    match filter {
        1 => each.for_each(|(out, ((&v, &left), _))| *out = v.wrapping_sub(left)),
        2 => each.for_each(|(out, ((&v, _), (&up, _)))| *out = v.wrapping_sub(up)),
        4 => each.for_each(|(out, ((&v, &left), (&up, &corner)))| {
            *out = v.wrapping_sub(paeth(left, up, corner));
        }),
        _ => each.for_each(|(out, ((&v, _), _))| *out = v),
    }
}

/// How far the bytes are from nothing: the less, the better a row packs.
fn weight(bytes: &[u8]) -> u64 {
    let far = |&b: &u8| u64::from((b as i8).unsigned_abs());
    bytes.iter().map(far).sum()
}

/// The rows as a PNG tells them, each after the filter it is told by.
fn told(words: &[u32], width: usize, clear: bool) -> Vec<u8> {
    let step = if clear { 4 } else { 3 };
    let length = width * step;
    let mut out = Vec::with_capacity((length + 1) * (words.len() / width));
    let (mut now, mut above) = (Vec::with_capacity(length), vec![0; length]);
    let (mut best, mut tried) = (vec![0; length], vec![0; length]);
    for words in words.chunks_exact(width) {
        now.clear();
        row(words, clear, &mut now);
        let (mut chosen, mut least) = (0, u64::MAX);
        for filter in FILTERS {
            filtered(filter, &now, &above, step, &mut tried);
            let weight = weight(&tried);
            if weight < least {
                (chosen, least) = (filter, weight);
                std::mem::swap(&mut best, &mut tried);
            }
        }
        out.push(chosen);
        out.extend_from_slice(&best);
        std::mem::swap(&mut now, &mut above);
    }
    out
}

const CRCS: [u32; 256] = {
    let mut table = [0; 256];
    let mut at = 0;
    while at < 256 {
        let mut crc = at as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = match crc & 1 {
                1 => crc >> 1 ^ 0xedb8_8320,
                _ => crc >> 1,
            };
            bit += 1;
        }
        table[at] = crc;
        at += 1;
    }
    table
};

fn crc(bytes: &[u8]) -> u32 {
    let next = |crc: u32, &b: &u8| CRCS[((crc ^ u32::from(b)) & 0xff) as usize] ^ crc >> 8;
    !bytes.iter().fold(u32::MAX, next)
}

fn adler(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1_u32, 0_u32);
    // As many as cannot overflow.
    for part in bytes.chunks(5552) {
        for &byte in part {
            a += u32::from(byte);
            b += a;
        }
        (a, b) = (a % 65521, b % 65521);
    }
    b << 16 | a
}

/// Appends `data` packed, as all that is packed in a file is.
pub fn pack(data: &[u8], out: &mut Vec<u8>) {
    out.extend([0x78, 0x5e]);
    deflate::deflate(data, out);
    out.extend(adler(data).to_be_bytes());
}

/// Appends a chunk whose content `write` appends.
pub fn chunk(kind: &[u8; 4], out: &mut Vec<u8>, write: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend([0; 4]);
    out.extend(kind);
    write(out);
    let length = (out.len() - start - 8) as u32;
    out[start..start + 4].copy_from_slice(&length.to_be_bytes());
    let crc = crc(&out[start + 4..]);
    out.extend(crc.to_be_bytes());
}

/// The picture of `words`, rows of `width`, as a file. With `clear`, they are
/// premultiplied ARGB, else nothing is seen through them. `None` of an empty
/// picture or half a row.
pub fn encode(words: &[u32], width: usize, clear: bool) -> Option<Vec<u8>> {
    if width == 0 || words.is_empty() || !words.len().is_multiple_of(width) {
        return None;
    }
    let size = [width, words.len() / width].map(u32::try_from);
    let [Ok(w), Ok(h)] = size else {
        return None;
    };
    let told = told(words, width, clear);
    let mut out = Vec::with_capacity(told.len() / 8 + 1024);
    out.extend(b"\x89PNG\r\n\x1a\n");
    chunk(b"IHDR", &mut out, |out| {
        out.extend(w.to_be_bytes());
        out.extend(h.to_be_bytes());
        // Eight bits a channel, with or without how opaque it is.
        out.extend([8, if clear { 6 } else { 2 }, 0, 0, 0]);
    });
    chunk(b"IDAT", &mut out, |out| {
        pack(&told, out);
    });
    chunk(b"IEND", &mut out, |_| {});
    Some(out)
}
