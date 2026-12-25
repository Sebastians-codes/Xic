use super::*;
use crate::mp4::tests::{boxes, parameters, sample, track, within, words};

const TABLE: [&[u8; 4]; 3] = [b"mdia", b"minf", b"stbl"];

/// Ten samples a second.
fn begun(sounds: usize) -> (Long, Vec<u8>) {
    let names: Vec<_> = (0..sounds).map(|n| n.to_string()).collect();
    Long::begin(Some(&track(&parameters())), &named(&names), 10)
}

fn named(names: &[String]) -> Vec<Named<'_>> {
    let names = names.iter().enumerate();
    names
        .map(|(track, name)| Named {
            track,
            name,
            on: track == 0,
        })
        .collect()
}

fn loud(frames: usize, level: i16) -> Vec<Frame> {
    vec![[level; 2]; frames]
}

fn add(long: &mut Long, file: &mut Vec<u8>, of: &[Sample], until: u64, sounds: &[Vec<Frame>]) {
    let from = long.samples.len() as u8;
    let bytes = of
        .iter()
        .zip(from..)
        .flat_map(|(s, n)| vec![n + 1; s.length]);
    file.extend(long.add(&Fragment {
        pictures: of,
        bytes: &bytes.collect::<Vec<_>>(),
        until: Duration::from_millis(until),
        sounds,
    }));
}

fn sealed(long: &Long, mut file: Vec<u8>, sounds: &[Named]) -> Vec<u8> {
    file.extend(long.end(Some(&track(&parameters())), sounds).unwrap());
    let (at, seal) = long.seal();
    file[at as usize..at as usize + 16].copy_from_slice(&seal);
    file
}

/// The bytes of all samples of the file's track `nth`, as its list has
/// them.
fn listed(file: &[u8], nth: usize) -> Vec<Vec<u8>> {
    let movie = boxes(end_of(file));
    let trak = movie.iter().filter(|b| b.0 == b"trak").nth(nth).unwrap();
    let table = within(trak.1, &TABLE);
    let (sizes, places) = (
        words(within(table, &[b"stsz"])),
        words(within(table, &[b"stco"])),
    );
    let runs = words(within(table, &[b"stsc"]));
    let runs: Vec<_> = runs[2..].chunks(3).map(|r| (r[0], r[1])).collect();
    let mut sample = 0;
    let mut all = Vec::new();
    for (chunk, &place) in (1..).zip(&places[2..]) {
        let of = runs.iter().rfind(|r| r.0 <= chunk).unwrap().1;
        let mut at = place as usize;
        for _ in 0..of {
            let size = match sizes[1] {
                0 => sizes[3 + sample],
                same => same,
            } as usize;
            all.push(file[at..at + size].to_vec());
            (at, sample) = (at + size, sample + 1);
        }
    }
    assert_eq!(sample, sizes[2] as usize);
    all
}

/// What a finished file says after its one block of data.
fn end_of(file: &[u8]) -> &[u8] {
    let (head, size) = (&file[SEAL as usize..], &file[SEAL as usize + 8..]);
    assert_eq!((words(&head[..4])[0], &head[4..8]), (1, &b"mdat"[..]));
    let size = u64::from_be_bytes(size[..8].try_into().unwrap());
    within(&head[size as usize..], &[b"moov"])
}

#[test]
fn a_finished_file_lists_every_picture_and_sound_where_it_is() {
    let (mut long, mut file) = begun(2);
    let sounds = |level| [loud(4, level), loud(4, 0)];
    let first = [sample(5, true, 100), sample(7, false, 110)];
    add(&mut long, &mut file, &first, 150, &sounds(9));
    add(&mut long, &mut file, &[], 0, &[loud(4, 0), loud(4, 0)]);
    add(
        &mut long,
        &mut file,
        &[sample(3, true, 150)],
        160,
        &sounds(7),
    );
    assert!(long.heard(0) && !long.heard(1));
    let names = ["A", "B"].into_iter().enumerate();
    let named: Vec<_> = names
        .map(|(track, name)| Named {
            track,
            name,
            on: true,
        })
        .collect();
    let file = sealed(&long, file, &named);
    assert_eq!(listed(&file, 0), [vec![1; 5], vec![2; 7], vec![3; 3]]);
    let tones = |level: i16| vec![[level.to_le_bytes(); 2].concat(); 4];
    assert_eq!(listed(&file, 1), [tones(9), tones(0), tones(7)].concat());
    assert_eq!(listed(&file, 2), [tones(0), tones(0), tones(0)].concat());
    let table = within(end_of(&file), &[b"trak", b"mdia", b"minf", b"stbl"]);
    // 10 ms, 40 ms until the next fragment's first, and 10 ms.
    assert_eq!(
        words(within(table, &[b"stts"])),
        [0, 3, 1, 900, 1, 3600, 1, 900]
    );
    assert_eq!(words(within(table, &[b"stss"])), [0, 2, 1, 3]);
}

#[test]
fn as_it_grows_each_fragment_says_where_its_own_bytes_are() {
    let (mut long, mut file) = begun(2);
    let head = file.len();
    let names: Vec<_> = boxes(&file).iter().map(|b| b.0.to_vec()).collect();
    assert_eq!(names, [b"ftyp", b"free", b"moov"]);
    let sounds = [loud(4, 0), loud(4, 5)];
    let pictures = [sample(5, true, 0), sample(7, false, 10)];
    add(&mut long, &mut file, &pictures, 20, &sounds);
    let new = &file[head..];
    let trafs = boxes(within(new, &[b"moof"]));
    let trafs: Vec<_> = trafs.iter().filter(|b| b.0 == b"traf").collect();
    let tracks = trafs.iter().map(|t| words(within(t.1, &[b"tfhd"]))[1]);
    assert_eq!(tracks.collect::<Vec<_>>(), [1, 2, 3]);
    let runs: Vec<_> = trafs
        .iter()
        .map(|t| words(within(t.1, &[b"trun"])))
        .collect();
    let at = |run: &Vec<u32>, length: usize| &new[run[2] as usize..run[2] as usize + length];
    assert_eq!(at(&runs[0], 12), [&[1; 5][..], &[2; 7][..]].concat());
    assert_eq!(runs[0][3..], [900, 5, ALONE, 900, 7, BUILT_ON]);
    assert_eq!(at(&runs[1], 16), [0; 16]);
    assert_eq!(at(&runs[2], 16), [5, 0].repeat(8));

    // From then on what is silent is that same silence, wherever it is.
    let before = file.len();
    add(&mut long, &mut file, &[], 0, &[loud(4, 0), loud(4, 7)]);
    let trafs = boxes(within(&file[before..], &[b"moof"]));
    let trafs: Vec<_> = trafs.iter().filter(|b| b.0 == b"traf").collect();
    let said = words(within(trafs[0].1, &[b"tfhd"]));
    assert_eq!(said[..3], [1, 2, 0]);
    assert_eq!(file[said[3] as usize..][..16], [0; 16]);
    assert_eq!(said[3], head as u32 + runs[1][2]);
    assert_eq!(words(within(trafs[0].1, &[b"trun"])), [1, 4, 0]);
    // With pictures alone nothing is said of sounds.
    let before = file.len();
    let picture = [sample(5, true, 20)];
    add(
        &mut long,
        &mut file,
        &picture,
        30,
        &[loud(0, 0), loud(0, 0)],
    );
    let trafs = boxes(within(&file[before..], &[b"moof"]));
    assert_eq!(trafs.iter().filter(|b| b.0 == b"traf").count(), 1);
}

#[test]
fn sound_alone_is_a_file_too_and_what_is_the_same_lies_there_once() {
    let names = ["All", "A", "B"].map(str::to_owned);
    let (mut long, mut file) = Long::begin(None, &named(&names), 10);
    assert_eq!(&file[8..12], b"M4A ");
    let head = file.len();
    add(
        &mut long,
        &mut file,
        &[],
        0,
        &[loud(10, 9), loud(10, 9), loud(10, 0)],
    );
    let one = file.len() - head;
    add(
        &mut long,
        &mut file,
        &[],
        0,
        &[loud(10, 16), loud(10, 9), loud(10, 7)],
    );
    // The first has the one second of silence, and one sound of the two.
    let data = |new: &[u8]| boxes(new).last().unwrap().1.len();
    assert_eq!(data(&file[head..head + one]), 2 * 40);
    assert_eq!(data(&file[head + one..]), 3 * 40);
    let trafs = boxes(within(&file[head..], &[b"moof"]));
    let tracks = trafs.iter().filter(|b| b.0 == b"traf");
    let tracks = tracks.map(|t| words(within(t.1, &[b"tfhd"]))[1]);
    assert_eq!(tracks.collect::<Vec<_>>(), [1, 2, 3]);
    file.extend(long.end(None, &named(&names)).unwrap());
    let (at, seal) = long.seal();
    file[at as usize..at as usize + 16].copy_from_slice(&seal);
    let tones = |level: i16| vec![[level.to_le_bytes(); 2].concat(); 10];
    assert_eq!(listed(&file, 0), [tones(9), tones(16)].concat());
    assert_eq!(listed(&file, 1), [tones(9), tones(9)].concat());
    assert_eq!(listed(&file, 2), [tones(0), tones(7)].concat());
    // The first is on, the others are there to be chosen.
    let movie = boxes(end_of(&file));
    let traks = movie.iter().filter(|b| b.0 == b"trak");
    let on = traks.map(|t| words(within(t.1, &[b"tkhd"]))[0]);
    assert_eq!(on.collect::<Vec<_>>(), [3, 2, 2]);
}

#[test]
fn rejects_sound_alone_of_no_sound() {
    let (long, _) = Long::begin(None, &[], 10);
    assert_eq!(long.end(None, &[]), Err(Refused::Empty));
}

#[test]
fn what_could_not_be_written_is_in_no_list() {
    let (mut long, mut file) = begun(1);
    add(
        &mut long,
        &mut file,
        &[sample(5, true, 0)],
        10,
        &[loud(4, 9)],
    );
    let whole = file.len();
    assert_eq!(long.length(1), Some(whole as u64));
    add(
        &mut long,
        &mut file,
        &[sample(6, true, 10)],
        20,
        &[loud(4, 9)],
    );
    long.cut(1);
    file.truncate(whole);
    let named = Named {
        track: 0,
        name: "A",
        on: true,
    };
    let file = sealed(&long, file, &[named]);
    assert_eq!(listed(&file, 0), [vec![1; 5]]);
    assert_eq!(listed(&file, 1).len(), 4);
}

#[test]
fn accepts_places_past_what_32_bits_count() {
    let (mut long, _) = begun(0);
    long.at = 1 << 33;
    add(&mut long, &mut Vec::new(), &[sample(5, true, 0)], 10, &[]);
    let end = long.end(Some(&track(&parameters())), &[]).unwrap();
    let table = within(&end, &[b"moov", b"trak", b"mdia", b"minf", b"stbl"]);
    let place = words(within(table, &[b"co64"]));
    assert_eq!(place[..3], [0, 1, 2]);
}

#[test]
fn rejects_an_end_with_nothing_before_it() {
    let (mut long, mut file) = begun(1);
    let end = |long: &Long| long.end(Some(&track(&parameters())), &[]).unwrap_err();
    assert_eq!(end(&long), Refused::Empty);
    add(&mut long, &mut file, &[], 0, &[loud(4, 9)]);
    assert_eq!(end(&long), Refused::Empty);
    add(
        &mut long,
        &mut file,
        &[sample(1, false, 0)],
        9,
        &[loud(4, 9)],
    );
    assert_eq!(end(&long), Refused::NoKeyFirst);
}
