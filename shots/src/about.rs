//! What the file of a photo tells beside its pixels: when it was taken, with what and where, and what
//! its colours mean. It is taken apart and written anew from what is known to be harmless: cameras put
//! a small picture of the whole into it, in which one would see all that was cut off or hidden. Pure.

use crate::unpack::unpacked;

/// How much is kept of what a file tells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keeps {
    #[default]
    All,
    /// All but where it was.
    NoPlace,
    /// What its colours mean, and no more.
    Nothing,
}

/// One thing that is told, its numbers with the large end first.
#[derive(Clone, Debug, PartialEq)]
struct Fact {
    tag: u16,
    kind: u16,
    of: Vec<u8>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct About {
    /// Of the picture, of how it was taken, and of where.
    facts: [Vec<Fact>; 3],
    /// What its colours mean, as an ICC profile.
    profile: Option<Vec<u8>>,
}

const TAKEN: u16 = 0x8769;
const PLACE: u16 = 0x8825;
const LIES: u16 = 0x0112;
/// What is told of the picture, its maker and its time; no preview, no notes of the camera's maker, no
/// number of the very camera.
const PICTURE: [u16; 6] = [0x010e, 0x010f, 0x0110, 0x0132, 0x013b, 0x8298];
/// More than that is no fact but a picture, or something broken.
const MOST: usize = 4000;
const ALL: usize = 60_000;
const PROFILE: usize = 4_000_000;

/// Whether that is known to tell how a photo was taken, and nothing else.
fn is_taken(tag: u16) -> bool {
    matches!(tag,
        0x829a | 0x829d | 0x8822 | 0x8827 | 0x8830..=0x8833 | 0x9000 | 0x9003 | 0x9004
        | 0x9010..=0x9012 | 0x9201..=0x920a | 0x9290..=0x9292 | 0xa001 | 0xa20e..=0xa210 | 0xa217
        | 0xa402..=0xa40a | 0xa40c | 0xa432..=0xa434)
}

/// The bytes one number of a kind has, and those of one of its parts.
fn sizes(kind: u16) -> Option<[usize; 2]> {
    Some(match kind {
        1 | 2 | 6 | 7 => [1, 1],
        3 | 8 => [2, 2],
        4 | 9 | 11 => [4, 4],
        5 | 10 => [8, 4],
        12 => [8, 8],
        _ => return None,
    })
}

fn four(bytes: &[u8], at: usize) -> Option<usize> {
    let of = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes(of.try_into().ok()?) as usize)
}

/// What is told in the way of TIFF, which is that of cameras.
struct Tiff<'a> {
    of: &'a [u8],
    /// The small end comes first.
    is_little: bool,
}

impl<'a> Tiff<'a> {
    fn new(of: &'a [u8]) -> Option<Self> {
        let is_little = match of.get(..4)? {
            b"II*\0" => true,
            b"MM\0*" => false,
            _ => return None,
        };
        Some(Self { of, is_little })
    }

    fn number(&self, at: usize, size: usize) -> Option<usize> {
        let of = self.of.get(at..at.checked_add(size)?)?;
        let add = |all: usize, byte: &u8| all << 8 | usize::from(*byte);
        Some(if self.is_little { of.iter().rev().fold(0, add) } else { of.iter().fold(0, add) })
    }

    /// The facts at a place of which `is_in` takes the tag.
    fn facts(&self, at: usize, is_in: impl Fn(u16) -> bool) -> Vec<Fact> {
        let many = self.number(at, 2).unwrap_or(0).min(400);
        (0..many)
            .filter_map(|nth| self.fact(at + 2 + nth * 12))
            .filter(|of| is_in(of.tag))
            .collect()
    }

    fn fact(&self, at: usize) -> Option<Fact> {
        let [tag, kind] = [self.number(at, 2)? as u16, self.number(at + 2, 2)? as u16];
        let [size, part] = sizes(kind)?;
        let long = self.number(at + 4, 4)?.checked_mul(size).filter(|long| *long <= MOST)?;
        let from = if long <= 4 { at + 8 } else { self.number(at + 8, 4)? };
        let mut of = self.of.get(from..from.checked_add(long)?)?.to_vec();
        if self.is_little {
            of.chunks_exact_mut(part).for_each(<[u8]>::reverse);
        }
        Some(Fact { tag, kind, of })
    }

    /// Where more is told of a kind.
    fn more(&self, at: usize, tag: u16) -> Option<usize> {
        let of = self.facts(at, |of| of == tag).pop()?;
        four(&of.of, 0)
    }
}

/// The boxes files of today are made of, with what is in each.
fn boxes(bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let kind: [u8; 4] = bytes.get(at + 4..at + 8)?.try_into().ok()?;
        let (head, long) = match four(bytes, at)? {
            0 => (8, bytes.len() - at),
            1 => (
                16,
                four(bytes, at + 8)?.checked_mul(1 << 32)?.checked_add(four(bytes, at + 12)?)?,
            ),
            long => (8, long),
        };
        let end = at.checked_add(long)?;
        let of = bytes.get(at + head..end)?;
        at = end;
        Some((kind, of))
    })
}

/// What begins with how far what counts is from there.
fn after_its_offset(of: &[u8]) -> Option<&[u8]> {
    of.get(four(of, 0)?.checked_add(4)?..)
}

/// The facts and the profile in a HEIC or an AVIF, where each is a thing by itself that is told of
/// elsewhere.
fn of_heif(bytes: &[u8]) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
    let inside = |all: &'_ [u8], kind: &[u8; 4], skip: usize| -> Option<Vec<u8>> {
        boxes(all).find(|(of, _)| of == kind).and_then(|(_, of)| of.get(skip..)).map(<[u8]>::to_vec)
    };
    let Some(meta) = inside(bytes, b"meta", 4) else { return (None, None) };
    let profile =
        inside(&meta, b"iprp", 0).and_then(|of| inside(&of, b"ipco", 0)).and_then(|all| {
            let is_one = |of: &&[u8]| of.starts_with(b"prof") || of.starts_with(b"rICC");
            boxes(&all)
                .filter(|(kind, _)| kind == b"colr")
                .map(|(_, of)| of)
                .find(is_one)
                .map(|of| of[4..].to_vec())
        });
    let two =
        |of: &[u8], at: usize| Some(usize::from(*of.get(at)?) << 8 | usize::from(*of.get(at + 1)?));
    // which of its things has the facts
    let which = || {
        let all = inside(&meta, b"iinf", 0)?;
        let skip = if *all.first()? == 0 { 6 } else { 8 };
        boxes(all.get(skip..)?).filter(|(kind, _)| kind == b"infe").find_map(|(_, of)| {
            let wide = match of.first()? {
                2 => 2,
                3 => 4,
                _ => return None,
            };
            let id = if wide == 2 { two(of, 4)? } else { four(of, 4)? };
            (of.get(6 + wide..10 + wide)? == b"Exif").then_some(id)
        })
    };
    let facts = || {
        let id = which()?;
        let of = inside(&meta, b"iloc", 0)?;
        let version = *of.first()?;
        let wides = two(&of, 4)?;
        let [offset, long, base, index] = [12, 8, 4, 0].map(|by| wides >> by & 15);
        let mut at = 6;
        let mut take = |wide: usize| -> Option<usize> {
            let number =
                of.get(at..at + wide)?.iter().fold(0, |all, byte| all << 8 | usize::from(*byte));
            at += wide;
            Some(number)
        };
        let (short, index) = (if version < 2 { 2 } else { 4 }, if version > 0 { index } else { 0 });
        for _ in 0..take(short)? {
            let own = take(short)?;
            let inside_meta = version > 0 && take(2)? & 15 == 1;
            take(2)?;
            let begin = take(base)?;
            let mut all = Vec::new();
            for _ in 0..take(2)? {
                take(index)?;
                let (from, long) = (begin.checked_add(take(offset)?)?, take(long)?);
                if own != id || long > 1 << 20 {
                    continue;
                }
                let data = if inside_meta { inside(&meta, b"idat", 0)? } else { bytes.to_vec() };
                all.extend_from_slice(data.get(from..from.checked_add(long)?)?);
            }
            if own == id {
                return Some(after_its_offset(&all)?.to_vec());
            }
        }
        None
    };
    (facts(), profile)
}

/// The parts of a JPEG before its pixels: of which kind, and what is in them.
fn segments(bytes: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    let mut at = 2;
    std::iter::from_fn(move || {
        let (mark, kind) = (*bytes.get(at)?, *bytes.get(at + 1)?);
        let long = usize::from(*bytes.get(at + 2)?) << 8 | usize::from(*bytes.get(at + 3)?);
        if mark != 0xff || long < 2 || matches!(kind, 0xd8..=0xda) {
            return None;
        }
        let of = bytes.get(at + 4..at + 2 + long)?;
        at += 2 + long;
        Some((kind, of))
    })
}

/// Those of a PNG.
fn chunks(bytes: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
    let mut at = 8;
    std::iter::from_fn(move || {
        let long = four(bytes, at)?;
        let part = bytes.get(at + 4..(at + 8).checked_add(long)?)?;
        at += 12 + long;
        part.split_first_chunk()
    })
}

/// Which way up the pixels of a PNG are to be seen, as cameras count the ways: 1 is as they are.
pub fn lies(png: &[u8]) -> usize {
    let of = chunks(png).find(|(kind, _)| *kind == b"eXIf").map(|(_, of)| of);
    let told = of.map(|of| of.strip_prefix(EXIF).unwrap_or(of)).and_then(Tiff::new);
    let way = told.and_then(|told| {
        let fact = told.facts(told.number(4, 4)?, |tag| tag == LIES).pop()?;
        fact.of.get(1).map(|way| usize::from(*way))
    });
    way.unwrap_or(1)
}

/// Those of a WebP.
fn riff(bytes: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    let mut at = 12;
    std::iter::from_fn(move || {
        let kind: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
        let long = u32::from_le_bytes(bytes.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let of = bytes.get(at + 8..(at + 8).checked_add(long)?)?;
        at += 8 + long + long % 2;
        Some((kind, of))
    })
}

/// A day as one says it, of how cameras do: 2024:05:03 12:30:00.
fn day(says: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let mut parts = says.split([':', ' ']).map(|part| part.parse::<usize>().ok());
    let [year, month, day] = [parts.next()??, parts.next()??, parts.next()??];
    Some(format!("{day} {} {year}", MONTHS.get(month.checked_sub(1)?)?))
}

const EXIF: &[u8] = b"Exif\0\0";
const ICC: &[u8] = b"ICC_PROFILE\0";

impl About {
    /// What the file of a picture tells. Of one that tells nothing, or not in a way that is known here,
    /// that is nothing.
    pub fn of(bytes: &[u8]) -> Self {
        let bare = |of: &[u8]| of.strip_prefix(EXIF).unwrap_or(of).to_vec();
        let (facts, profile) = if bytes.starts_with(&[0xff, 0xd8]) {
            let facts = segments(bytes).find(|(kind, of)| *kind == 0xe1 && of.starts_with(EXIF));
            let parts = segments(bytes).filter(|(kind, _)| *kind == 0xe2);
            let mut parts: Vec<&[u8]> = parts
                .filter_map(|(_, of)| of.strip_prefix(ICC))
                .filter(|of| of.len() > 2)
                .collect();
            parts.sort_by_key(|of| of[0]);
            let profile = parts.iter().flat_map(|of| of[2..].iter().copied()).collect();
            (facts.map(|(_, of)| bare(of)), Some(profile))
        } else if bytes.starts_with(b"\x89PNG") {
            let of = |kind: &[u8; 4]| chunks(bytes).find(|(of, _)| *of == kind).map(|(_, of)| of);
            // after its name and the one way to pack it there is
            let profile = of(b"iCCP").and_then(|of| {
                let name = of.iter().position(|byte| *byte == 0)?;
                unpacked(of.get(name + 2..)?, PROFILE)
            });
            (of(b"eXIf").map(bare), profile)
        } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            let of = |kind: &[u8; 4]| riff(bytes).find(|(of, _)| of == kind).map(|(_, of)| of);
            (of(b"EXIF").map(bare), of(b"ICCP").map(<[u8]>::to_vec))
        } else if bytes.get(4..8) == Some(b"ftyp") {
            of_heif(bytes)
        } else if bytes.get(4..8) == Some(b"JXL ") {
            let facts = boxes(bytes).find(|(kind, _)| kind == b"Exif").map(|(_, of)| of);
            (facts.and_then(after_its_offset).map(<[u8]>::to_vec), None)
        } else {
            (None, None)
        };
        // one for grey or for ink says nothing of what is red, green and blue here
        let is_one = |of: &Vec<u8>| {
            (128..PROFILE).contains(&of.len()) && of[36..40] == *b"acsp" && of[16..20] == *b"RGB "
        };
        Self {
            facts: facts.map_or_else(Default::default, |of| told(&of)),
            profile: profile.filter(is_one),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.profile.is_none() && self.facts.iter().all(Vec::is_empty)
    }

    /// Whether it tells where the photo was taken.
    pub fn has_place(&self) -> bool {
        // the first is only how that is written
        self.facts[2].iter().any(|fact| fact.tag > 0)
    }

    pub fn kept(&self, keeps: Keeps) -> Self {
        let mut kept = self.clone();
        match keeps {
            Keeps::All => {}
            Keeps::NoPlace => kept.facts[2].clear(),
            Keeps::Nothing => kept.facts = Default::default(),
        }
        kept
    }

    /// As cameras write it. `None` where there is nothing to tell.
    fn tiff(&self) -> Option<Vec<u8>> {
        if self.facts.iter().all(Vec::is_empty) {
            return None;
        }
        let long = |facts: &[Fact]| {
            2 + facts.len() * 12 + 4 + facts.iter().map(|of| padded(of.of.len())).sum::<usize>()
        };
        let [picture, taken, place] = &self.facts;
        let number = |tag, to: usize| Fact { tag, kind: 4, of: (to as u32).to_be_bytes().into() };
        let mut first = picture.clone();
        // the pixels lie as they are to be seen
        first.push(Fact { tag: LIES, kind: 3, of: vec![0, 1] });
        let more = [(TAKEN, taken), (PLACE, place)];
        let has = more.iter().filter(|(_, facts)| !facts.is_empty());
        let mut at = 8 + long(&first) + has.count() * 12;
        for (tag, facts) in more {
            if !facts.is_empty() {
                first.push(number(tag, at));
                at += long(facts);
            }
        }
        let mut out = b"MM\0*\0\0\0\x08".to_vec();
        for facts in [&first, taken, place] {
            if !facts.is_empty() {
                write(facts, &mut out);
            }
        }
        Some(out)
    }

    /// The same JPEG with all of this in it.
    pub fn into_jpeg(&self, jpeg: Vec<u8>) -> Vec<u8> {
        let mut parts = Vec::new();
        let mut part = |kind: u8, of: &[&[u8]]| {
            let long = 2 + of.iter().map(|of| of.len()).sum::<usize>();
            parts.extend([0xff, kind]);
            parts.extend((long as u16).to_be_bytes());
            of.iter().for_each(|of| parts.extend_from_slice(of));
        };
        if let Some(tiff) = self.tiff() {
            part(0xe1, &[EXIF, &tiff]);
        }
        if let Some(profile) = &self.profile {
            let all: Vec<&[u8]> = profile.chunks(65_000).collect();
            for (nth, of) in all.iter().enumerate() {
                part(0xe2, &[ICC, &[nth as u8 + 1, all.len() as u8], of]);
            }
        }
        // the one that says that it is a JPEG stays the first
        let first = segments(&jpeg).next().filter(|(kind, _)| *kind == 0xe0);
        let at = 2 + first.map_or(0, |(_, of)| of.len() + 4);
        [&jpeg[..at], &parts, &jpeg[at..]].concat()
    }

    pub fn into_png(&self, png: Vec<u8>) -> Vec<u8> {
        let mut parts = Vec::new();
        if let Some(profile) = &self.profile {
            png::chunk(b"iCCP", &mut parts, |out| {
                out.extend(b"ICC\0\0");
                png::pack(profile, out);
            });
        }
        if let Some(tiff) = self.tiff() {
            png::chunk(b"eXIf", &mut parts, |out| out.extend(tiff));
        }
        // right after what says how large it is
        let at = 33.min(png.len());
        [&png[..at], &parts, &png[at..]].concat()
    }

    /// What it tells, in words: when it was taken, with what, and that it says where. Nothing of what
    /// its colours are.
    pub fn told(&self) -> String {
        let text = |part: usize, tag: u16| {
            let fact = self.facts[part].iter().find(|fact| fact.tag == tag)?;
            let says = String::from_utf8_lossy(&fact.of);
            let says = says.trim_matches(|ch: char| ch.is_control() || ch == ' ');
            (!says.is_empty()).then(|| says.to_owned())
        };
        let day = text(1, 0x9003).or_else(|| text(0, 0x0132)).and_then(|says| day(&says));
        let camera = text(0, 0x0110).or_else(|| text(0, 0x010f));
        let taken = match (day, camera) {
            (Some(day), Some(camera)) => format!("Taken on {day} with the {camera}."),
            (Some(day), None) => format!("Taken on {day}."),
            (None, Some(camera)) => format!("Taken with the {camera}."),
            (None, None) => String::new(),
        };
        let place = if self.has_place() { "It says where." } else { "" };
        format!("{taken} {place}").trim().to_owned()
    }

    /// The same WebP, which has to say first what it has.
    pub fn into_webp(&self, webp: Vec<u8>, [w, h]: [usize; 2], is_clear: bool) -> Vec<u8> {
        if self.is_empty() {
            return webp;
        }
        let tiff = self.tiff();
        let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
        let mut part = |kind: &[u8; 4], of: &[u8]| {
            out.extend(kind);
            out.extend((of.len() as u32).to_le_bytes());
            out.extend_from_slice(of);
            out.extend(std::iter::repeat_n(0, of.len() % 2));
        };
        let flag = |is_on: bool, of: u8| if is_on { of } else { 0 };
        let has =
            flag(self.profile.is_some(), 0x20) | flag(is_clear, 0x10) | flag(tiff.is_some(), 8);
        let side = |long: usize| (long as u32 - 1).to_le_bytes();
        let ([w0, w1, w2, _], [h0, h1, h2, _]) = (side(w), side(h));
        part(b"VP8X", &[has, 0, 0, 0, w0, w1, w2, h0, h1, h2]);
        if let Some(profile) = &self.profile {
            part(b"ICCP", profile);
        }
        for (kind, of) in
            riff(&webp).filter(|(kind, _)| matches!(kind, b"ALPH" | b"VP8 " | b"VP8L"))
        {
            part(&kind, of);
        }
        if let Some(tiff) = &tiff {
            part(b"EXIF", tiff);
        }
        let long = (out.len() as u32 - 8).to_le_bytes();
        out[4..8].copy_from_slice(&long);
        out
    }
}

/// Each begins at an even place.
fn padded(long: usize) -> usize {
    if long <= 4 { 0 } else { long + long % 2 }
}

fn write(facts: &[Fact], out: &mut Vec<u8>) {
    let mut facts: Vec<&Fact> = facts.iter().collect();
    facts.sort_by_key(|fact| fact.tag);
    let mut at = out.len() + 2 + facts.len() * 12 + 4;
    let mut after = Vec::new();
    out.extend((facts.len() as u16).to_be_bytes());
    for Fact { tag, kind, of } in facts {
        let size = sizes(*kind).map_or(1, |[size, _]| size);
        out.extend(tag.to_be_bytes());
        out.extend(kind.to_be_bytes());
        out.extend(((of.len() / size) as u32).to_be_bytes());
        if of.len() <= 4 {
            out.extend(of);
            out.extend(std::iter::repeat_n(0, 4 - of.len()));
            continue;
        }
        out.extend((at as u32).to_be_bytes());
        after.extend_from_slice(of);
        after.extend(std::iter::repeat_n(0, of.len() % 2));
        at += padded(of.len());
    }
    // no more of them: that would be the small picture
    out.extend([0; 4]);
    out.extend(after);
}

/// What is kept of all that a camera wrote.
fn told(tiff: &[u8]) -> [Vec<Fact>; 3] {
    let Some(tiff) = Tiff::new(tiff) else { return Default::default() };
    let first = tiff.number(4, 4).unwrap_or(0);
    let at = |tag: u16| tiff.more(first, tag);
    let mut facts = [
        tiff.facts(first, |tag| PICTURE.contains(&tag)),
        at(TAKEN).map_or_else(Vec::new, |at| tiff.facts(at, is_taken)),
        at(PLACE).map_or_else(Vec::new, |at| tiff.facts(at, |tag| tag < 0x20)),
    ];
    let mut all = 0;
    for fact in &mut facts {
        fact.sort_by_key(|fact| fact.tag);
        fact.dedup_by_key(|fact| fact.tag);
        fact.retain(|fact| {
            all += fact.of.len() + 12;
            all < ALL
        });
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fact(tag: u16, kind: u16, of: &[u8]) -> Fact {
        Fact { tag, kind, of: of.to_vec() }
    }

    fn photo() -> About {
        let mut profile = vec![7; 300];
        profile[36..40].copy_from_slice(b"acsp");
        profile[16..20].copy_from_slice(b"RGB ");
        let facts = [
            vec![fact(0x010f, 2, b"Maker\0"), fact(0x0132, 2, b"2026:07:04 12:30:00\0")],
            vec![fact(0x829a, 5, &[0, 0, 0, 1, 0, 0, 0, 250]), fact(0x8827, 3, &[1, 144])],
            vec![fact(0, 1, &[2, 3, 0, 0]), fact(1, 2, b"N\0"), fact(2, 5, &[9; 24])],
        ];
        About { facts, profile: Some(profile) }
    }

    /// A JPEG of no pixels.
    const JPEG: &[u8] = b"\xff\xd8\xff\xe0\0\x04ab\xff\xda\0\x02pixels\xff\xd9";

    #[test]
    fn what_a_file_tells_is_told_by_one_made_of_it() {
        let photo = photo();
        let jpeg = photo.into_jpeg(JPEG.to_vec());
        assert!(jpeg.starts_with(&JPEG[..8]) && jpeg.ends_with(&JPEG[8..]));
        assert_eq!(About::of(&jpeg), photo);
        let pixels = crate::pixels::Pixels { w: 2, h: 1, of: vec![0xff00_0000; 2] };
        let png = photo.into_png(pixels.png().unwrap());
        assert_eq!(About::of(&png), photo);
        assert_eq!(crate::pixels::Pixels::of_png(png).unwrap(), pixels);
        let webp = photo.into_webp(b"RIFF\x0e\0\0\0WEBPVP8 \x01\0\0\0x\0".to_vec(), [2, 1], false);
        assert_eq!(About::of(&webp), photo);
        assert_eq!(u32::from_le_bytes(webp[4..8].try_into().unwrap()) as usize, webp.len() - 8);
        // what grey means is nothing that colours could go by
        let mut grey = photo.clone();
        grey.profile.as_mut().unwrap()[16..20].copy_from_slice(b"GRAY");
        assert!(About::of(&grey.into_jpeg(JPEG.to_vec())).profile.is_none());
        // one that tells nothing stays as it is
        assert_eq!(About::default().into_jpeg(JPEG.to_vec()), JPEG);
        assert!(About::of(JPEG).is_empty() && About::of(b"").is_empty());
    }

    #[test]
    fn where_it_was_can_be_left_out() {
        let photo = photo();
        assert!(photo.has_place() && !photo.kept(Keeps::NoPlace).has_place());
        let rest = About::of(&photo.kept(Keeps::NoPlace).into_jpeg(JPEG.to_vec()));
        assert_eq!((&rest.facts[..2], rest.facts[2].len()), (&photo.facts[..2], 0));
        let none = photo.kept(Keeps::Nothing);
        assert!(none.tiff().is_none() && none.profile.is_some());
    }

    /// As most cameras write it: the small end first, lying on its side, with a small picture of all.
    fn of_a_camera() -> Vec<u8> {
        let mut of = b"II*\0\x08\0\0\0".to_vec();
        let entry = |of: &mut Vec<u8>, tag: u16, kind: u16, many: u32, to: [u8; 4]| {
            of.extend(tag.to_le_bytes());
            of.extend(kind.to_le_bytes());
            of.extend(many.to_le_bytes());
            of.extend(to);
        };
        of.extend(3u16.to_le_bytes());
        entry(&mut of, LIES, 3, 1, [6, 0, 0, 0]);
        entry(&mut of, 0x0110, 2, 3, *b"X1\0\0");
        entry(&mut of, TAKEN, 4, 1, 50u32.to_le_bytes());
        // the next facts are those of the small picture
        of.extend(98u32.to_le_bytes());
        assert_eq!(of.len(), 50);
        of.extend(3u16.to_le_bytes());
        entry(&mut of, 0x829a, 5, 1, 92u32.to_le_bytes());
        entry(&mut of, 0x8827, 3, 1, [200, 0, 0, 0]);
        entry(&mut of, 0x927c, 7, 7, 92u32.to_le_bytes());
        of.extend([0; 4]);
        of.truncate(92);
        of.extend([1, 0, 0, 0, 125, 0, 0, 0]);
        of.extend(b"SMALL PICTURE OF ALL");
        of
    }

    #[test]
    fn nothing_is_left_of_the_small_picture_and_of_how_it_lay() {
        let of = told(&of_a_camera());
        assert_eq!(of[0], [fact(0x0110, 2, b"X1\0")]);
        assert_eq!(
            of[1],
            [fact(0x829a, 5, &[0, 0, 0, 1, 0, 0, 0, 125]), fact(0x8827, 3, &[0, 200])]
        );
        let about = About { facts: of, ..About::default() };
        let tiff = about.tiff().unwrap();
        assert!(!tiff.windows(5).any(|part| part == b"SMALL"));
        let lies = Tiff::new(&tiff).unwrap().facts(8, |tag| tag == LIES);
        assert_eq!(lies, [fact(LIES, 3, &[0, 1])], "the pixels are upright already");
    }

    #[test]
    fn what_is_broken_tells_less_and_breaks_nothing() {
        let whole = photo().into_jpeg(JPEG.to_vec());
        let camera = of_a_camera();
        for end in 0..whole.len() {
            let _ = About::of(&whole[..end]);
        }
        for (nth, to) in (0..camera.len()).flat_map(|nth| [0, 1, 127, 255].map(|to| (nth, to))) {
            let mut of = camera.clone();
            of[nth] = to;
            let about = About { facts: told(&of), ..About::default() };
            let _ = about.tiff();
        }
    }
}
