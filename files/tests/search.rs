//! Searching below real folders, made for each test in the build folder.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use files::read::{Found, Hit, Kind, Query, Search, Within};

fn place(name: &str) -> PathBuf {
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("search-{name}"));
    let _ = fs::remove_dir_all(&place);
    fs::create_dir_all(&place).unwrap();
    place
}

/// Files with something in them, and the folders they need.
fn write(place: &Path, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = place.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

struct Open {
    search: Search,
    news: Receiver<Found>,
    root: PathBuf,
}

impl Open {
    fn new(root: &Path, hidden: bool) -> Self {
        let (send, news) = channel();
        let search = Search::open(root, hidden, move |found| _ = send.send(found));
        Self { search, news, root: root.to_owned() }
    }

    fn ask(&self, within: Within, text: &str) -> Found {
        let query = Query { text: text.into(), within };
        self.search.ask(query.clone());
        loop {
            let found = self.news.recv_timeout(Duration::from_secs(20)).expect("an answer");
            if found.query == query && found.done {
                return found;
            }
        }
    }

    /// The paths of the hits below the root, in their order.
    fn paths(&self, within: Within, text: &str) -> Vec<String> {
        self.ask(within, text).hits.iter().map(|hit| self.below(hit)).collect()
    }

    fn below(&self, hit: &Hit) -> String {
        hit.path.strip_prefix(&self.root).unwrap().to_string_lossy().into_owned()
    }
}

fn empty(place: &Path, names: &[&str]) {
    let files: Vec<_> = names.iter().map(|&name| (name, "")).collect();
    write(place, &files);
}

#[test]
fn the_best_names_come_first() {
    let place = place("best");
    empty(
        &place,
        &[
            "remain.txt",
            "a/b/main.rs",
            "my-main-file",
            "main",
            "mainly",
            "node_modules/x/main",
            "a/main",
            "m-a-i-n",
            "ReMain.c",
            "XMAIN",
        ],
    );
    let open = Open::new(&place, false);
    let expected = [
        "main",
        "a/main",
        "a/b/main.rs",
        "mainly",
        // a big letter after a small one begins a word
        "ReMain.c",
        "my-main-file",
        "XMAIN",
        "remain.txt",
        "m-a-i-n",
        "node_modules/x/main",
    ];
    assert_eq!(open.paths(Within::Names, "main"), expected);
}

#[test]
fn words_may_stand_in_the_folders_above() {
    let place = place("above");
    empty(&place, &["src/read/folder.rs", "src/folder.rs", "read.rs", "docs/read/x.md"]);
    let open = Open::new(&place, false);
    assert_eq!(open.paths(Within::Names, "read folder"), ["src/read/folder.rs"]);
    assert_eq!(open.paths(Within::Names, "read/x"), ["docs/read/x.md"]);
    // also further up, and the short name first
    assert_eq!(open.paths(Within::Names, "src folder"), ["src/folder.rs", "src/read/folder.rs"]);
    // before a slash it must be a folder, and one word must be in the name itself
    assert_eq!(open.paths(Within::Names, "read/rs"), ["src/read/folder.rs"]);
    assert_eq!(open.paths(Within::Names, "docs"), ["docs"]);
    // a pattern is for the name, whatever stands above it
    assert_eq!(open.paths(Within::Names, "docs/*.md"), ["docs/read/x.md"]);
    assert_eq!(open.paths(Within::Names, "src/*.rs"), ["src/folder.rs", "src/read/folder.rs"]);
    assert_eq!(open.paths(Within::Names, "docs/*.rs"), [""; 0]);
    // a name with both words goes before one that has them only with its folder
    empty(&place, &["xread-xfolder"]);
    let open = Open::new(&place, false);
    let expected = ["xread-xfolder", "src/read/folder.rs"];
    assert_eq!(open.paths(Within::Names, "read folder"), expected);
}

#[test]
fn patterns_letter_size_and_accents() {
    let place = place("patterns");
    empty(&place, &["a.jpg", "b.JPG", "c.jpg.txt", "Übung.md", "straße"]);
    let open = Open::new(&place, false);
    assert_eq!(open.paths(Within::Names, "*.jpg"), ["a.jpg", "b.JPG"]);
    assert_eq!(open.paths(Within::Names, "ubung"), ["Übung.md"]);
    let found = open.ask(Within::Names, "ÜB");
    let hit = &found.hits[0];
    assert_eq!((hit.name().as_ref(), hit.spots.len(), hit.spots[0].clone()), ("Übung.md", 1, 0..3));
}

#[test]
fn letters_apart_are_a_last_resort() {
    let place = place("letters");
    let too_far = "f and then l and much later m and n";
    empty(&place, &["file_manager.rs", "flame.rs", "xfmx", too_far]);
    let open = Open::new(&place, false);
    assert_eq!(open.paths(Within::Names, "flmn"), ["file_manager.rs"]);
    let hit = &open.ask(Within::Names, "flmn").hits[0];
    let name = hit.name();
    let marked: String = hit.spots.iter().map(|spot| &name[spot.clone()]).collect();
    assert_eq!(marked, "flmn");
    // with enough good names they stay away
    (0..25).for_each(|n| empty(&place, &[&format!("flmn{n}")]));
    let found = Open::new(&place, false).ask(Within::Names, "flmn");
    assert_eq!((found.total, found.hits.len()), (25, 25));
}

#[test]
fn hidden_files_only_when_asked_for() {
    let place = place("hidden");
    empty(&place, &[".secret/note", "note", ".note"]);
    assert_eq!(Open::new(&place, false).paths(Within::Names, "note"), ["note"]);
    let all = Open::new(&place, true).paths(Within::Names, "note");
    assert_eq!(all, ["note", ".secret/note", ".note"]);
}

#[test]
fn a_link_is_found_but_never_followed() {
    let place = place("links");
    empty(&place, &["real/inside"]);
    symlink("..", place.join("real/inside-up")).unwrap();
    symlink("nowhere", place.join("inside-lost")).unwrap();
    let open = Open::new(&place, false);
    let found = open.ask(Within::Names, "inside");
    let hits: Vec<_> = found.hits.iter().map(|hit| (open.below(hit), hit.kind, hit.link)).collect();
    let expected = [
        ("real/inside".into(), Kind::File, false),
        ("real/inside-up".into(), Kind::Folder, true),
        ("inside-lost".into(), Kind::Broken, true),
    ];
    assert_eq!(hits, expected);
    fs::write(place.join("real/text"), "text").unwrap();
    symlink("text", place.join("real/text-too")).unwrap();
    let found = Open::new(&place, false).ask(Within::Contents, "text");
    assert_eq!((found.total, found.seen, found.unreadable), (1, 2, 0));
}

#[test]
fn an_empty_text_finds_nothing_and_a_deleted_file_is_no_hit() {
    let place = place("nothing");
    empty(&place, &["one", "one more"]);
    let open = Open::new(&place, false);
    assert!(open.ask(Within::Names, "  ").hits.is_empty());
    assert_eq!(open.ask(Within::Names, "one").total, 2);
    fs::remove_file(place.join("one")).unwrap();
    let found = open.ask(Within::Names, "one");
    assert_eq!((found.total, open.below(&found.hits[0])), (1, "one more".to_owned()));
}

#[test]
fn more_hits_than_anybody_reads_are_counted() {
    let place = place("many");
    (0..3000).for_each(|n| fs::write(place.join(format!("file {n}")), "").unwrap());
    let found = Open::new(&place, false).ask(Within::Names, "file");
    assert_eq!((found.hits.len(), found.total), (1000, 3000));
    assert!(found.hits.iter().all(|hit| hit.facts.is_some()));
    // short names before long ones, and of those the first in the alphabet
    assert_eq!(found.hits[0].name(), "file 0");
    assert_eq!(found.hits[10].name(), "file 10");
}

#[test]
fn contents_come_with_their_lines() {
    let place = place("contents");
    let long = format!("{}needle{}", "x".repeat(5000), "y".repeat(5000));
    write(
        &place,
        &[
            ("a.txt", "one\n   a Needle here, needle there  \n\nno\nneedle\nfür needle"),
            ("b/ü.txt", "eins\nGRÖSSE\n"),
            ("long.txt", &long),
            ("binary", "\0needle"),
            (".git/x", "needle"),
            ("none.txt", "need le"),
        ],
    );
    let open = Open::new(&place, true);
    let found = open.ask(Within::Contents, "needle");
    let mut hits: Vec<&Hit> = found.hits.iter().collect();
    hits.sort_by_key(|hit| hit.path.clone());
    assert_eq!(hits.iter().map(|hit| open.below(hit)).collect::<Vec<_>>(), ["a.txt", "long.txt"]);

    let lines = &hits[0].lines;
    assert_eq!((hits[0].line_count, lines.len()), (3, 3));
    assert_eq!((lines[0].number, lines[0].text.as_str()), (2, "a Needle here, needle there"));
    assert_eq!(lines[0].spots, [2..8, 15..21]);
    assert_eq!((lines[1].number, lines[1].text.as_str()), (5, "needle"));

    let line = &hits[1].lines[0];
    assert!(line.text.starts_with("…xxx") && line.text.ends_with("yyy…"), "{}", line.text);
    assert!(line.text.chars().count() < 250);
    assert_eq!(&line.text[line.spots[0].clone()], "needle");

    let found = open.ask(Within::Contents, "größe");
    assert_eq!((found.hits[0].lines[0].number, found.hits[0].lines[0].spots[0].clone()), (2, 0..7));
}

#[test]
fn lines_are_counted_over_the_blocks_a_big_file_is_read_in() {
    let place = place("blocks");
    let mut text = String::new();
    for n in 1..=60_000 {
        text.push_str(if n % 1000 == 7 { "here it is\n" } else { "nothing on this line\n" });
    }
    // a line longer than a block, too
    let one = format!("{}\n{} the end", "x".repeat(700_000), "y".repeat(700_000));
    write(&place, &[("big", &text), ("one", &one)]);
    let open = Open::new(&place, false);
    let line = &open.ask(Within::Contents, "the end").hits[0].lines[0];
    assert_eq!((line.number, &line.text[line.text.len() - 8..]), (2, " the end"));
    let found = open.ask(Within::Contents, "it is");
    let hit = &found.hits[0];
    assert_eq!((hit.line_count, hit.lines.len()), (60, 50));
    let numbers: Vec<u32> = hit.lines.iter().map(|line| line.number).collect();
    assert_eq!(numbers, (0..50).map(|n| n * 1000 + 7).collect::<Vec<u32>>());
}

#[test]
fn a_line_longer_than_a_block_is_one_line() {
    const BLOCK: usize = 256 << 10;
    let place = place("long");
    // across the end of every piece it could be read in, also with letters of several bytes
    for (at, word) in (BLOCK - 8..=BLOCK + 1).flat_map(|at| [(at, "needle"), (at, "ne\u{301}édle")])
    {
        let text = format!("{}{word}{}\nlast", "x".repeat(at), "y".repeat(BLOCK));
        write(&place, &[(&format!("{at} {}", word.len()), &text)]);
    }
    // and what follows it is counted line by line again
    let long = "needle, ".repeat(BLOCK / 2);
    let often = format!("first\n{long}\n{}", "needle\n".repeat(100_000));
    write(&place, &[("often", &often)]);
    let open = Open::new(&place, false);
    let found = open.ask(Within::Contents, "needle");
    let (often, once): (Vec<_>, Vec<_>) = found.hits.iter().partition(|hit| hit.name() == "often");
    let numbers: Vec<u32> = often[0].lines.iter().map(|line| line.number).collect();
    assert_eq!((often[0].line_count, &numbers[..2]), (100_001, &[2, 3][..]));
    assert_eq!(once.iter().map(|hit| hit.line_count).collect::<Vec<_>>(), [1; 20]);
    let found = open.ask(Within::Contents, "last");
    assert_eq!(found.hits.iter().map(|hit| hit.lines[0].number).collect::<Vec<_>>(), [2; 20]);
}

#[test]
fn text_as_windows_writes_it_is_found_too() {
    let place = place("wide");
    let text = "\u{feff}first\r\nGrüße 👍 an alle\r\n";
    let bytes = |unit: fn(u16) -> [u8; 2]| text.encode_utf16().flat_map(unit).collect::<Vec<u8>>();
    fs::write(place.join("little"), bytes(u16::to_le_bytes)).unwrap();
    fs::write(place.join("big"), bytes(u16::to_be_bytes)).unwrap();
    // begins alike, but is no text
    let none = text.replace("first", "\0").encode_utf16().flat_map(u16::to_le_bytes).collect();
    fs::write::<_, Vec<u8>>(place.join("none"), none).unwrap();
    let open = Open::new(&place, false);
    let found = open.ask(Within::Contents, "grüsse 👍");
    let lines: Vec<_> = found.hits.iter().map(|hit| (hit.line_count, &hit.lines[0])).collect();
    assert_eq!(lines.len(), 2);
    for (count, line) in lines {
        assert_eq!((count, line.number, line.text.as_str()), (1, 2, "Grüße 👍 an alle"));
    }
}

#[test]
fn names_that_more_than_one_file_has() {
    let place = place("twins");
    empty(
        &place,
        &[
            "a/x.txt",
            "b/x.txt",
            "X.txt",
            "b/two",
            "two",
            "c/two",
            "one",
            "folder/a",
            "z/folder/b",
            "node_modules/one",
        ],
    );
    let open = Open::new(&place, false);
    assert_eq!(open.paths(Within::Twins, ""), ["b/two", "c/two", "two", "a/x.txt", "b/x.txt"]);
    assert_eq!(open.paths(Within::Twins, "tw"), ["b/two", "c/two", "two"]);
    let found = open.ask(Within::Twins, "tw");
    assert_eq!((found.total, found.hits[0].spots[0].clone()), (3, 0..2));
}

#[test]
fn only_the_last_question_is_answered_to_its_end() {
    let place = place("last");
    (0..300).for_each(|n| write(&place, &[(&format!("{n}/file{n}"), "text")]));
    let open = Open::new(&place, false);
    for text in ["f", "fi", "fil", "file", "file2"] {
        open.search.ask(Query { text: text.into(), within: Within::Names });
    }
    assert_eq!(open.ask(Within::Names, "file29").hits[0].name(), "file29");
    let after = open.news.recv_timeout(Duration::from_millis(100));
    assert!(after.is_err(), "nothing comes after the end");
}

#[test]
fn a_closed_search_says_no_more() {
    let place = place("closed");
    (0..200).for_each(|n| write(&place, &[(&format!("{n}/file"), "text")]));
    let Open { search, news, .. } = Open::new(&place, false);
    search.ask(Query { text: "text".into(), within: Within::Contents });
    drop(search);
    let end = Instant::now() + Duration::from_secs(5);
    // the channel ends when the last thread has let go of it
    while !matches!(news.recv_timeout(Duration::from_secs(5)), Err(e) if e == std::sync::mpsc::RecvTimeoutError::Disconnected)
    {
        assert!(Instant::now() < end);
    }
}

/// `cargo test --release --test search -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn how_long_300_000_files_take() {
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join("search-300000");
    if !place.exists() {
        let words = ["main", "report", "photo", "index", "notes", "invoice", "track", "module"];
        for dir in 0..3000 {
            let dir = place.join(format!("{}/{}{}", dir / 100, words[dir % 7], dir));
            fs::create_dir_all(&dir).unwrap();
            for n in 0..100 {
                let word = words[(n * 7 + n / 8) % 8];
                let text = format!("{word}\nline of {n}\n").repeat(if n < 10 { 100 } else { 0 });
                fs::write(dir.join(format!("{word}_{n:03}.txt")), text).unwrap();
            }
        }
    }
    let ms = |since: Instant| since.elapsed().as_secs_f64() * 1000.0;
    let began = Instant::now();
    let open = Open::new(&place, false);
    let found = open.ask(Within::Names, "invoice_0");
    println!(
        "open and first answer, {} names: {:.1} ms, {} hits",
        found.seen,
        ms(began),
        found.total
    );
    for text in ["m", "ma", "mai", "main", "main_0", "photo29 track", "*7.txt", "mdl", "zzz", ""] {
        let (mut first, mut whole) = (Vec::new(), Vec::new());
        let mut total = 0;
        for _ in 0..5 {
            let query = Query { text: text.into(), within: Within::Names };
            let began = Instant::now();
            open.search.ask(query);
            let found = open.news.recv().unwrap();
            first.push(ms(began));
            let mut done = found.done;
            total = found.total;
            while !done {
                done = open.news.recv().unwrap().done;
            }
            whole.push(ms(began));
        }
        first.sort_by(f64::total_cmp);
        whole.sort_by(f64::total_cmp);
        println!("{text:>14}: {:5.1} ms, all facts {:5.1} ms, {total} hits", first[2], whole[2]);
    }
    for (within, text) in
        [(Within::Contents, "line of 7"), (Within::Contents, "nowhere"), (Within::Twins, "")]
    {
        let began = Instant::now();
        let found = open.ask(within, text);
        println!("{within:?} {text:?}: {:.1} ms, {} of {}", ms(began), found.total, found.seen);
    }
}
