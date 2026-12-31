use std::fs;
use std::path::PathBuf;
use std::process::Command;

use miniz_oxide::deflate::compress_to_vec;

use super::*;

/// A zip of these files, packed, as a program would write it.
pub fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = Vec::new();
    let mut list = Vec::new();
    for (name, bytes) in files {
        // a book is known by what stands unpacked at its start
        let way = if *name == "mimetype" { STORED } else { DEFLATED };
        add(&mut zip, &mut list, name, bytes, way);
    }
    end(&mut zip, &list, files.len() as u16);
    zip
}

fn add(zip: &mut Vec<u8>, list: &mut Vec<u8>, name: &str, bytes: &[u8], way: u16) {
    let at = zip.len() as u32;
    let packed = if way == STORED { bytes.to_vec() } else { compress_to_vec(bytes, 6) };
    let mut words = [20u16, 0, way, 0, 0x21].map(u16::to_le_bytes).concat();
    let numbers = [sum(bytes), packed.len() as u32, bytes.len() as u32];
    words.extend(numbers.map(u32::to_le_bytes).concat());
    words.extend([name.len() as u16, 0].map(u16::to_le_bytes).concat());
    zip.extend([b"PK\x03\x04", &words[..], name.as_bytes(), &packed].concat());
    list.extend([b"PK\x01\x02\x14\0", &words[..], &[0; 10], &at.to_le_bytes()].concat());
    list.extend(name.as_bytes());
}

fn end(zip: &mut Vec<u8>, list: &[u8], entries: u16) {
    let at = zip.len() as u32;
    zip.extend(list);
    zip.extend(
        [b"PK\x05\x06\0\0\0\0", &[entries, entries].map(u16::to_le_bytes).concat()[..]].concat(),
    );
    zip.extend([list.len() as u32, at].map(u32::to_le_bytes).concat());
    zip.extend([0, 0]);
}

/// A folder of the test's own, empty.
fn folder(name: &str) -> PathBuf {
    let folder = PathBuf::from("target/test-folders/zip").join(name);
    _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn open_with(name: &str, bytes: &[u8], limits: Limits) -> Result<Zip, Wrong> {
    let path = folder(name).join("x.zip");
    fs::write(&path, bytes).unwrap();
    Zip::open(File::open(path).unwrap(), limits)
}

fn open(name: &str, bytes: &[u8]) -> Result<Zip, Wrong> {
    open_with(name, bytes, Limits::default())
}

fn read(zip: &Zip, name: &str) -> Result<Vec<u8>, Wrong> {
    zip.read(zip.find(name).unwrap())
}

/// Bytes that pack neither to nothing nor not at all.
fn some(len: usize) -> Vec<u8> {
    let mut seed = 7u32;
    let mut next = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as u8 % 23
    };
    (0..len).map(|_| next()).collect()
}

#[test]
fn what_was_packed_comes_out_again() {
    let large = some(700_000);
    let zip = zipped(&[("a.txt", b"one"), ("Dir/B.txt", &large), ("none", b"")]);
    let zip = open("again", &zip).unwrap();
    assert_eq!(zip.entries().len(), 3);
    assert_eq!(read(&zip, "a.txt").unwrap(), b"one");
    assert_eq!(read(&zip, "Dir/B.txt").unwrap(), large);
    assert_eq!(read(&zip, "dir/b.TXT").unwrap(), large);
    assert!(read(&zip, "none").unwrap().is_empty());
    assert!(zip.find("b.txt").is_none());
    let start = zip.start(zip.find("dir/b.txt").unwrap(), 5000).unwrap();
    assert_eq!(start, large[..5000]);
}

#[test]
fn a_zip_of_another_program_is_read() {
    let folder = folder("other");
    fs::write(folder.join("b.txt"), some(300_000)).unwrap();
    fs::write(folder.join("ü.txt"), "x").unwrap();
    for way in ["deflate", "store"] {
        let out = folder.join(format!("{way}.zip"));
        let mut command = Command::new("bsdtar");
        command.args(["--format", "zip", "--options"]).arg(format!("zip:compression={way}"));
        command.arg("-cf").arg(&out).arg("-C").arg(&folder).args(["b.txt", "ü.txt"]);
        assert!(command.env("LC_ALL", "C.UTF-8").status().unwrap().success());
        let zip = Zip::open(File::open(out).unwrap(), Limits::default()).unwrap();
        assert_eq!(read(&zip, "b.txt").unwrap(), some(300_000));
        assert_eq!(read(&zip, "ü.txt").unwrap(), b"x");
    }
}

#[test]
fn a_remark_at_the_end_and_a_program_before_it_change_nothing() {
    let mut zip = [&some(3000)[..], &zipped(&[("a", b"one")])].concat();
    let remark = b"PK\x05\x06 is how a zip ends, and this remark goes on";
    let at = zip.len() - 2;
    zip[at] = remark.len() as u8;
    zip.extend(remark);
    assert_eq!(read(&open("remark", &zip).unwrap(), "a").unwrap(), b"one");
}

#[test]
fn the_large_numbers_of_a_zip64_are_read() {
    let (mut zip, mut list) = (some(100), Vec::new());
    let at = zip.len() as u64;
    add(&mut zip, &mut list, "a", b"one", STORED);
    list[42..46].fill(0xff);
    list[20..28].fill(0xff);
    let extra = [1u16, 24].map(u16::to_le_bytes).concat();
    list[30..32].copy_from_slice(&28u16.to_le_bytes());
    list.extend([extra, [3u64, 3, at].map(u64::to_le_bytes).concat()].concat());
    let from = zip.len() as u64;
    zip.extend(&list);
    let end = zip.len() as u64;
    zip.extend(b"PK\x06\x06");
    zip.extend(44u64.to_le_bytes());
    zip.extend([0; 12]);
    zip.extend([1, 1, list.len() as u64, from].map(u64::to_le_bytes).concat());
    zip.extend([b"PK\x06\x07\0\0\0\0", &end.to_le_bytes()[..], &[1, 0, 0, 0]].concat());
    zip.extend([b"PK\x05\x06\0\0\0\0", &[0xff; 12][..], &[0, 0]].concat());
    let zip = open("zip64", &zip).unwrap();
    assert_eq!((zip.entries()[0].len, read(&zip, "a").unwrap()), (3, b"one".to_vec()));
}

#[test]
fn what_is_damaged_or_locked_says_so() {
    let whole = zipped(&[("a", &some(5000)), ("b", b"two")]);
    assert!(matches!(open("empty", b""), Err(Wrong::NoZip)));
    assert!(matches!(open("text", &some(4000)), Err(Wrong::NoZip)));
    assert!(matches!(open("cut", &whole[..whole.len() - 1]), Err(Wrong::NoZip)));

    let mut bytes = whole.clone();
    bytes[1000] ^= 0x10;
    let zip = open("flipped", &bytes).unwrap();
    assert!(matches!(read(&zip, "a"), Err(Wrong::Damaged)));
    assert_eq!(read(&zip, "b").unwrap(), b"two");

    let list = whole.windows(4).position(|bytes| bytes == b"PK\x01\x02").unwrap();
    let with = |at: usize, value: &[u8]| {
        let mut bytes = whole.clone();
        bytes[list + at..][..value.len()].copy_from_slice(value);
        read(&open("changed", &bytes).unwrap(), "a")
    };
    assert!(matches!(with(8, &[1]), Err(Wrong::Locked)));
    assert!(matches!(with(10, &[14]), Err(Wrong::Packing(14))));
    assert!(matches!(with(24, &[1, 0, 0, 0]), Err(Wrong::Damaged)));
    assert!(matches!(with(24, &[0xff, 0xff, 0xff, 0x7f]), Err(Wrong::TooLarge)));
    // beyond the end, and where no entry begins
    assert!(matches!(with(42, &[0xfe, 0xff, 0xff, 0xff]), Err(Wrong::Damaged)));
    assert!(matches!(with(42, &[9]), Err(Wrong::Damaged)));
    // stored, as it says, but longer than the file
    assert!(matches!(with(10, &[0]), Err(Wrong::Damaged)));
}

#[test]
fn what_comes_out_is_counted_and_not_what_is_said() {
    let zip = zipped(&[("zeros", &vec![0; 3 << 20]), ("small", b"one")]);
    let least = Limits { entries: 2, each: 1 << 20, total: 4 << 20 };
    let list = zip.windows(4).position(|bytes| bytes == b"PK\x01\x02").unwrap();
    let mut lying = zip.clone();
    lying[list + 24..][..4].copy_from_slice(&10u32.to_le_bytes());
    let lying = open_with("lying", &lying, least).unwrap();
    assert!(matches!(read(&lying, "zeros"), Err(Wrong::TooLarge)));
    assert_eq!(lying.start(lying.find("zeros").unwrap(), 99).unwrap(), [0; 99]);

    let zip = open_with("often", &zip, least).unwrap();
    let start = |most| zip.start(zip.find("zeros").unwrap(), most).map(|bytes| bytes.len());
    assert_eq!(start(1 << 20).unwrap(), 1 << 20);
    let often = (0..9).map_while(|_| start(1 << 20).ok()).count();
    assert!(often < 4, "{often}");

    let few = Limits { entries: 1, ..least };
    assert!(matches!(
        open_with("few", &zipped(&[("a", b""), ("b", b"")]), few),
        Err(Wrong::TooLarge)
    ));
}

/// Whatever is wrong in it, a zip is read or refused, and soon.
#[test]
fn no_change_of_a_byte_does_harm() {
    let whole = zipped(&[("a", &some(300)), ("b/c", b"two"), ("d", &[0; 5000])]);
    let limits = Limits { each: 1 << 16, total: 1 << 20, ..Limits::default() };
    let path = folder("changed-anywhere").join("x.zip");
    for at in 0..whole.len() {
        for value in [0, 1, 0x7f, 0xff] {
            let mut bytes = whole.clone();
            bytes[at] = value;
            fs::write(&path, &bytes).unwrap();
            let Ok(zip) = Zip::open(File::open(&path).unwrap(), limits) else { continue };
            for entry in zip.entries() {
                assert!(zip.read(entry).map_or(0, |bytes| bytes.len()) <= 1 << 16);
            }
        }
    }
}

#[test]
fn the_checksum_is_the_one_zips_have() {
    assert_eq!(sum(b"123456789"), 0xcbf4_3926);
    assert_eq!(sum(b""), 0);
}
