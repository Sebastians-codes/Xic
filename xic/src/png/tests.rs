//! A PNG read back by a reader of our own, as simple as can be.

use super::*;

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn bits(&mut self, count: usize) -> usize {
        let bit = |at: usize| usize::from(self.bytes[at / 8] >> (at % 8) & 1);
        let value = (0..count).map(|i| bit(self.at + i) << i).sum();
        self.at += count;
        value
    }

    /// A symbol of the code whose lengths these are.
    fn symbol(&mut self, lengths: &[usize]) -> usize {
        let (mut code, mut first) = (0, 0);
        for length in 1..=15 {
            code = code << 1 | self.bits(1);
            first <<= 1;
            let mut those = (0..lengths.len()).filter(|&s| lengths[s] == length);
            let count = those.clone().count();
            if code < first + count {
                return those.nth(code - first).unwrap();
            }
            first += count;
        }
        panic!("no such code");
    }

    fn codes(&mut self) -> (Vec<usize>, Vec<usize>) {
        let (literals, distances) = (self.bits(5) + 257, self.bits(5) + 1);
        let count = self.bits(4) + 4;
        let mut own = [0; 19];
        let order = [
            16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
        ];
        order[..count].iter().for_each(|&s| own[s] = self.bits(3));
        let mut all = Vec::new();
        while all.len() < literals + distances {
            let (value, count) = match self.symbol(&own) {
                16 => (*all.last().unwrap(), 3 + self.bits(2)),
                17 => (0, 3 + self.bits(3)),
                18 => (0, 11 + self.bits(7)),
                length => (length, 1),
            };
            all.extend(std::iter::repeat_n(value, count));
        }
        let distances = all.split_off(literals);
        (all, distances)
    }

    /// The value of a code that shares its extra bits with `1 << shared`.
    fn joined(&mut self, code: usize, shared: usize) -> usize {
        if code < 2 << shared {
            return code;
        }
        let extra = (code >> shared) - 1;
        let high = (1 << shared) + (code & ((1 << shared) - 1));
        (high << extra) + self.bits(extra)
    }
}

fn inflated(bytes: &[u8]) -> Vec<u8> {
    let mut from = Reader { bytes, at: 0 };
    let mut out = Vec::new();
    loop {
        let last = from.bits(1);
        assert_eq!(from.bits(2), 2);
        let (literals, distances) = from.codes();
        loop {
            let symbol = from.symbol(&literals);
            let length = match symbol {
                0..256 => {
                    out.push(symbol as u8);
                    continue;
                }
                256 => break,
                285 => 258,
                code => 3 + from.joined(code - 257, 2),
            };
            let code = from.symbol(&distances);
            let back = 1 + from.joined(code, 1);
            (0..length).for_each(|_| out.push(out[out.len() - back]));
        }
        if last == 1 {
            assert_eq!(from.at.div_ceil(8), bytes.len());
            return out;
        }
    }
}

fn packed(data: &[u8]) -> usize {
    let mut out = Vec::new();
    deflate::deflate(data, &mut out);
    assert!(inflated(&out) == data, "{} bytes come out else", data.len());
    out.len()
}

fn noise(count: usize) -> Vec<u8> {
    let mut state = 0x1234_5678_u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state as u8
    };
    (0..count).map(|_| next()).collect()
}

#[test]
fn what_is_packed_comes_out_as_it_was() {
    for data in [
        &b""[..],
        b"a",
        b"ab",
        b"aaaaaaaaaaaaa",
        b"abcabcabcabcabcabd",
    ] {
        packed(data);
    }
    let noise = noise(70_000);
    assert!(packed(&noise) < 71_000);
    // Repeats as far back as they may lie, and a little further.
    for apart in [32_767, 32_768, 32_769] {
        let mut data = noise[..apart].to_vec();
        data.extend_from_slice(&noise[..500]);
        packed(&data);
    }
}

#[test]
fn what_repeats_packs_small() {
    assert!(packed(&vec![7; 1 << 20]) < 1200);
    let line = b"the same line over and over, ";
    assert!(packed(&line.repeat(1000)) < 300);
}

/// Counts as uneven as can be ask for codes longer than there are.
#[test]
fn codes_stay_as_short_as_the_format_allows() {
    let (mut a, mut b) = (1, 1);
    let mut data = Vec::new();
    for symbol in 0..21_u8 {
        data.extend(std::iter::repeat_n(symbol, a));
        (a, b) = (b, a + b);
    }
    // Scattered, so that they stay single bytes.
    let count = data.len();
    let step = 10_007;
    let scattered: Vec<u8> = (0..count).map(|i| data[i * step % count]).collect();
    packed(&scattered);
}

/// The size, colour type and rows of a PNG.
fn read(png: &[u8]) -> (u32, u32, u8, Vec<u8>) {
    assert_eq!(png[..8], *b"\x89PNG\r\n\x1a\n");
    let word = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
    let (mut at, mut body, mut head) = (8, &[][..], (0, 0, 0));
    while at < png.len() {
        let length = word(at) as usize;
        let end = at + 8 + length;
        assert_eq!(word(end), crc(&png[at + 4..end]));
        match &png[at + 4..at + 8] {
            b"IHDR" => head = (word(at + 8), word(at + 12), png[at + 17]),
            b"IDAT" => body = &png[at + 8..end],
            _ => assert_eq!(end + 4, png.len()),
        }
        at = end + 4;
    }
    let rows = inflated(&body[2..body.len() - 4]);
    assert_eq!(body[body.len() - 4..], adler(&rows).to_be_bytes());
    assert_eq!(u16::from_be_bytes([body[0], body[1]]) % 31, 0);
    (head.0, head.1, head.2, unfiltered(&rows, head.0, head.2))
}

fn unfiltered(told: &[u8], width: u32, kind: u8) -> Vec<u8> {
    let step = if kind == 6 { 4 } else { 3 };
    let length = width as usize * step;
    let mut out: Vec<u8> = Vec::new();
    for row in told.chunks(length + 1) {
        let start = out.len();
        for (i, &v) in row[1..].iter().enumerate() {
            let up = if start > 0 {
                out[start + i - length]
            } else {
                0
            };
            let left = if i >= step { out[start + i - step] } else { 0 };
            let corner = match i >= step && start > 0 {
                true => out[start + i - length - step],
                false => 0,
            };
            out.push(v.wrapping_add(match row[0] {
                0 => 0,
                1 => left,
                2 => up,
                4 => paeth(left, up, corner),
                other => panic!("filter {other}"),
            }));
        }
    }
    out
}

#[test]
fn a_picture_reads_back_with_its_colours() {
    let words: Vec<u32> = noise(35 * 20 * 4)
        .chunks(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let smooth: Vec<u32> = (0..35 * 20).map(|i| i % 35 * 0x0002_0304).collect();
    for words in [words, smooth] {
        let (w, h, kind, bytes) = read(&encode(&words, 35, false).unwrap());
        assert_eq!((w, h, kind), (35, 20, 2));
        let colours = words.iter().flat_map(|w| {
            let [b, g, r, _] = w.to_le_bytes();
            [r, g, b]
        });
        assert!(bytes == colours.collect::<Vec<_>>());
    }
}

#[test]
fn what_is_clear_stays_so_with_its_colour_whole() {
    let words = [0xff10_2030, 0x8040_0000, 0, 0x0100_0001];
    let (_, _, kind, bytes) = read(&encode(&words, 2, true).unwrap());
    let wanted = [16, 32, 48, 255, 128, 0, 0, 128, 0, 0, 0, 0, 0, 0, 255, 1];
    assert_eq!((kind, &bytes[..]), (6, &wanted[..]));
}

#[test]
fn rejects_an_empty_picture_and_half_a_row() {
    assert!(encode(&[], 4, false).is_none());
    assert!(encode(&[0; 4], 0, false).is_none());
    assert!(encode(&[0; 5], 4, false).is_none());
}
