use super::*;

pub(super) fn parameters() -> Parameters {
    Parameters {
        sequence: vec![0x67, 100, 0, 51, 9],
        picture: vec![0x68, 5],
    }
}

pub(super) fn track(parameters: &Parameters) -> Track<'_> {
    Track {
        width: 64,
        height: 48,
        parameters,
        refresh: Duration::from_millis(10),
    }
}

pub(super) fn sample(length: usize, key: bool, ms: u64) -> Sample {
    let at = Duration::from_millis(ms);
    Sample { length, key, at }
}

/// What the box at the end of `path` holds.
pub(super) fn within<'a>(mut bytes: &'a [u8], path: &[&[u8; 4]]) -> &'a [u8] {
    for &name in path {
        loop {
            let length = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
            let (this, rest) = bytes.split_at(length);
            if &this[4..8] == name {
                bytes = &this[8..];
                break;
            }
            bytes = rest;
        }
    }
    bytes
}

pub(super) fn words(bytes: &[u8]) -> Vec<u32> {
    let words = bytes.as_chunks::<4>().0.iter();
    words.map(|&w| u32::from_be_bytes(w)).collect()
}

const TABLE: [&[u8; 4]; 5] = [b"moov", b"trak", b"mdia", b"minf", b"stbl"];

fn in_table(file: &[u8], name: &[u8; 4]) -> Vec<u32> {
    words(within(within(file, &TABLE), &[name]))
}

#[test]
fn the_pictures_begin_where_the_file_says() {
    let set = parameters();
    let samples = [sample(5, true, 0), sample(7, false, 10)];
    let file = head(&track(&set), &samples, &[]).unwrap();
    assert_eq!(in_table(&file, b"stco"), [0, 1, file.len() as u32]);
    assert_eq!(in_table(&file, b"stsz"), [0, 0, 2, 5, 7]);
    let last = &file[file.len() - 8..];
    assert_eq!((words(last)[0], &last[4..]), (8 + 12, &b"mdat"[..]));
}

#[test]
fn each_picture_is_shown_until_the_next_and_the_keys_are_told() {
    let set = parameters();
    let at = [(0, true), (10, false), (20, false), (50, true)];
    let samples = at.map(|(ms, key)| sample(1, key, 1000 + ms));
    let file = head(&track(&set), &samples, &[]).unwrap();
    // 10, 10 and 30 ms, then the last for a refresh.
    let shown = [0, 3, 2, 900, 1, 2700, 1, 900];
    assert_eq!(in_table(&file, b"stts"), shown);
    assert_eq!(in_table(&file, b"stss"), [0, 2, 1, 4]);
    let movie = words(within(&file, &[b"moov", b"mvhd"]));
    assert_eq!(movie[3..5], [SCALE, 5400]);
}

#[test]
fn rounding_of_times_does_not_add_up() {
    let set = parameters();
    let at = |n: u32| Duration::from_secs(1) * n / 165;
    let samples: Vec<_> = (0..1651)
        .map(|n| Sample {
            length: 1,
            key: n == 0,
            at: at(n),
        })
        .collect();
    let shown = shown(&track(&set), &samples);
    let sum: u32 = shown[..1650].iter().sum();
    assert!(sum.abs_diff(10 * SCALE) <= 1, "{sum}");
}

#[test]
fn the_decoder_gets_the_parameters() {
    let set = parameters();
    let file = head(&track(&set), &[sample(1, true, 0)], &[]).unwrap();
    let entry = &within(within(&file, &TABLE), &[b"stsd"])[8..];
    // The entry's own numbers come before the boxes in it.
    let found = within(&within(entry, &[b"avc1"])[78..], &[b"avcC"]);
    let begins = [
        1, 100, 0, 51, 0xff, 0xe1, 0, 5, 0x67, 100, 0, 51, 9, 1, 0, 2, 0x68, 5,
    ];
    assert_eq!(found[..18], begins);
}

/// The boxes at one level, by name.
pub(super) fn boxes(mut bytes: &[u8]) -> Vec<(&[u8], &[u8])> {
    let mut all = Vec::new();
    while !bytes.is_empty() {
        let length = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
        all.push((&bytes[4..8], &bytes[8..length]));
        bytes = &bytes[length..];
    }
    all
}

#[test]
fn each_sound_has_its_name_and_its_place_after_the_pictures() {
    let set = parameters();
    let sound = |name| Sound {
        name,
        rate: 48_000,
        frames: 480,
    };
    let samples = [sample(5, true, 0), sample(7, false, 10)];
    let sounds = [sound("A game"), sound("Discord")];
    let file = head(&track(&set), &samples, &sounds).unwrap();
    let movie = boxes(within(&file, &[b"moov"]));
    let traks: Vec<_> = movie.iter().filter(|b| b.0 == b"trak").collect();
    assert_eq!(traks.len(), 3);
    let table: [&[u8; 4]; 3] = [b"mdia", b"minf", b"stbl"];
    let begins = traks.iter().map(|t| {
        let place = within(within(t.1, &table), &[b"stco"]);
        words(place)[2] as usize - file.len()
    });
    assert_eq!(begins.collect::<Vec<_>>(), [0, 12, 12 + 1920]);
    let name = |t: usize| &within(traks[t].1, &[b"mdia", b"hdlr"])[24..];
    assert_eq!((name(1), name(2)), (&b"A game\0"[..], &b"Discord\0"[..]));
    // The first is heard, the other only there.
    let flags = |t: usize| words(within(traks[t].1, &[b"tkhd"]))[0];
    assert_eq!((flags(1), flags(2)), (3, 2));
    let last = &file[file.len() - 8..];
    assert_eq!(words(last)[0], 8 + 12 + 2 * 1920);
}

#[test]
fn accepts_one_key_picture() {
    assert!(head(&track(&parameters()), &[sample(1, true, 0)], &[]).is_ok());
}

#[test]
fn rejects_no_pictures_a_first_one_that_is_no_key_and_too_many_bytes() {
    let set = parameters();
    let refused = |samples: &[Sample]| head(&track(&set), samples, &[]).unwrap_err();
    assert_eq!(refused(&[]), Refused::Empty);
    assert_eq!(refused(&[sample(1, false, 0)]), Refused::NoKeyFirst);
    let huge = [sample(u32::MAX as usize, true, 0)];
    assert_eq!(refused(&huge), Refused::TooLarge);
}
