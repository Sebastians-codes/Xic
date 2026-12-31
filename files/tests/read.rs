//! Folders on a real disk, all of them made below the build folder.

use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use files::read::{Folder, Kind, Look, Shown, Sort, State};

/// A new empty folder for one test.
fn place(name: &str) -> PathBuf {
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("read-{name}"));
    let _ = fs::remove_dir_all(&place);
    fs::create_dir_all(&place).unwrap();
    place
}

struct Open {
    folder: Folder,
    news: Receiver<Shown>,
    last: Option<Shown>,
}

impl Open {
    fn new(path: &Path, look: Look) -> Self {
        let (send, news) = channel();
        let folder = Folder::open(path, look, move |shown| _ = send.send(shown));
        Self { folder, news, last: None }
    }

    /// Waits for news that `wanted` holds for.
    fn until(&mut self, wanted: impl Fn(&Shown) -> bool) -> &Shown {
        let end = Instant::now() + Duration::from_secs(10);
        while !self.last.as_ref().is_some_and(&wanted) {
            match self.news.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(shown) => self.last = Some(shown),
                Err(_) => panic!("never came; the last was {:?}", self.last.as_ref().map(names)),
            }
        }
        self.last.as_ref().unwrap()
    }

    fn ready(&mut self) -> &Shown {
        self.until(|shown| matches!(shown.state, State::Ready))
    }

    fn until_names(&mut self, expected: &str) -> &Shown {
        self.until(|shown| matches!(shown.state, State::Ready) && names(shown) == expected)
    }
}

fn names(shown: &Shown) -> String {
    let names: Vec<_> = shown.iter().map(|e| e.name.to_string_lossy().into_owned()).collect();
    names.join(" ")
}

#[test]
fn a_folder_comes_whole_and_in_order() {
    let place = place("whole");
    fs::create_dir(place.join("music")).unwrap();
    for (name, size) in [("file10", 10), ("file9", 9), (".secret", 5), ("Draft~", 1)] {
        fs::write(place.join(name), vec![b'x'; size]).unwrap();
    }
    fs::write(place.join(".hidden"), "Draft~\n").unwrap();
    std::os::unix::fs::symlink("music", place.join("to music")).unwrap();
    std::os::unix::fs::symlink("nowhere", place.join("broken")).unwrap();

    let mut open = Open::new(&place, Look::default());
    let shown = open.ready();
    assert_eq!(names(shown), "music to music broken file9 file10");
    assert_eq!((shown.folders, shown.files, shown.hidden, shown.filtered), (2, 3, 3, 0));
    let kinds: Vec<_> = shown.iter().map(|e| (e.kind, e.link)).collect();
    let (folder, file) = (Kind::Folder, (Kind::File, false));
    assert_eq!(kinds, [(folder, false), (folder, true), (Kind::Broken, true), file, file]);
    assert_eq!(shown.get(4).unwrap().facts.unwrap().size, 10);
    assert!(shown.live);
    assert!(open.news.try_recv().is_err(), "a small folder comes in one piece");

    open.folder.set_look(Look { hidden: true, sort: Sort::Size, ..Look::default() });
    let shown = open.until(|shown| shown.look.hidden);
    assert_eq!(names(shown), "music to music Draft~ .secret .hidden broken file9 file10");

    open.folder.set_look(Look { filter: "FILE 1".into(), ..Look::default() });
    let shown = open.until(|shown| !shown.look.filter.is_empty());
    assert_eq!((names(shown), shown.filtered), ("file10".into(), 4));
}

#[test]
fn changes_come_by_themselves_and_a_renamed_file_stays_itself() {
    let place = place("changes");
    fs::write(place.join("a"), "").unwrap();
    fs::write(place.join("b"), "").unwrap();
    let mut open = Open::new(&place, Look::default());
    let a = open.ready().get(0).unwrap().id;

    fs::write(place.join("c"), "new").unwrap();
    open.until_names("a b c");
    fs::rename(place.join("a"), place.join("z")).unwrap();
    let shown = open.until_names("b c z");
    assert_eq!(shown.row_of(a), Some(2));
    fs::remove_file(place.join("b")).unwrap();
    open.until_names("c z");
    fs::write(place.join("c"), "longer").unwrap();
    open.until(|shown| shown.get(0).unwrap().facts.unwrap().size == 6);

    // as an editor saves: the file goes aside, a new one takes its name
    fs::rename(place.join("z"), place.join("z~")).unwrap();
    fs::write(place.join("z"), "saved").unwrap();
    fs::remove_file(place.join("z~")).unwrap();
    open.until(|shown| shown.bytes == 11);
    let shown = open.until_names("c z");
    assert_eq!(shown.row_named(OsStr::new("z")), Some(1));
}

#[test]
fn many_renamed_files_all_stay_themselves() {
    let place = place("renames");
    for n in 0..200 {
        fs::write(place.join(format!("old {n:03}")), "").unwrap();
    }
    let mut open = Open::new(&place, Look::default());
    let ids: Vec<_> = open.ready().iter().map(|e| e.id).collect();
    for n in 0..200 {
        fs::rename(place.join(format!("old {n:03}")), place.join(format!("new {n:03}"))).unwrap();
        std::thread::sleep(Duration::from_micros(n * 5));
    }
    let shown = open.until(|shown| shown.iter().all(|e| e.name.as_bytes().starts_with(b"new")));
    assert!(shown.iter().map(|e| e.id).eq(ids));
}

#[test]
fn one_folder_open_twice_goes_on_when_one_is_closed() {
    let place = place("twice");
    let mut left = Open::new(&place, Look::default());
    let mut right = Open::new(&place, Look::default());
    left.ready();
    right.ready();
    drop(left);
    fs::write(place.join("a"), "").unwrap();
    right.until_names("a");
}

#[test]
fn a_file_put_over_another_keeps_the_id_of_the_name() {
    let place = place("over");
    fs::write(place.join("page"), "old").unwrap();
    let mut open = Open::new(&place, Look::default());
    let page = open.ready().get(0).unwrap().id;
    fs::write(place.join(".page.new"), "longer").unwrap();
    fs::rename(place.join(".page.new"), place.join("page")).unwrap();
    let shown = open.until(|shown| shown.bytes == 6 && shown.hidden == 0);
    assert_eq!(shown.row_of(page), Some(0));
}

#[test]
fn an_id_is_never_another_files() {
    let place = place("ids");
    fs::write(place.join("a"), "").unwrap();
    let mut open = Open::new(&place, Look::default());
    let a = open.ready().get(0).unwrap().id;
    fs::remove_file(place.join("a")).unwrap();
    open.until_names("");
    fs::write(place.join("b"), "").unwrap();
    let shown = open.until_names("b");
    assert!(shown.entry(a).is_none());
}

#[test]
fn a_folder_that_goes_says_so_and_can_be_read_when_it_is_back() {
    let place = place("goes");
    let folder = place.join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("a"), "").unwrap();
    let mut open = Open::new(&folder, Look::default());
    open.ready();
    fs::rename(&folder, place.join("elsewhere")).unwrap();
    let shown = open.until(|shown| matches!(shown.state, State::Gone));
    assert_eq!(names(shown), "a");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("b"), "").unwrap();
    open.folder.refresh();
    open.until_names("b");
    fs::write(folder.join("c"), "").unwrap();
    open.until_names("b c");
}

#[test]
fn a_folder_closed_to_us_says_so_and_comes_back_when_it_is_open_again() {
    use std::os::unix::fs::PermissionsExt;
    // a run that failed leaves it closed
    let old = Path::new(env!("CARGO_TARGET_TMPDIR")).join("read-closed");
    let _ = fs::set_permissions(old, fs::Permissions::from_mode(0o700));
    let place = place("closed");
    fs::write(place.join("a"), "").unwrap();
    let mut open = Open::new(&place, Look::default());
    open.ready();
    let mode = |mode| fs::set_permissions(&place, fs::Permissions::from_mode(mode)).unwrap();
    mode(0o000);
    if fs::read_dir(&place).is_ok() {
        return; // root may read everything
    }
    let shown = open.until(|shown| matches!(shown.state, State::Failed(_)));
    assert_eq!(names(shown), "a");
    mode(0o700);
    open.until_names("a");
    fs::write(place.join("b"), "").unwrap();
    open.until_names("a b");
}

#[test]
fn a_rotated_log_keeps_its_id_on_its_own_file() {
    let place = place("rotate");
    for name in ["log", "log.1", "log.2"] {
        fs::write(place.join(name), "").unwrap();
    }
    let mut open = Open::new(&place, Look::default());
    let shown = open.ready();
    let ids = [0, 1, 2].map(|row| shown.get(row).unwrap().id);
    fs::remove_file(place.join("log.2")).unwrap();
    fs::rename(place.join("log.1"), place.join("log.2")).unwrap();
    fs::rename(place.join("log"), place.join("log.1")).unwrap();
    let shown = open.until_names("log.1 log.2");
    let now = ids.map(|id| shown.entry(id).map(|entry| entry.name.to_str().unwrap()));
    assert_eq!(now, [Some("log.1"), Some("log.2"), None]);
}

#[test]
fn links_and_other_names_of_a_file_show_what_changed_beside_them() {
    let place = place("beside");
    fs::create_dir(place.join("folder")).unwrap();
    std::os::unix::fs::symlink("folder", place.join("link")).unwrap();
    fs::write(place.join("one"), "1").unwrap();
    fs::hard_link(place.join("one"), place.join("two")).unwrap();
    let mut open = Open::new(&place, Look::default());
    open.ready();
    let two = |shown: &Shown| {
        let two = shown.get(shown.row_named(OsStr::new("two")).unwrap()).unwrap();
        two.facts.map(|facts| (facts.size, facts.links))
    };
    fs::remove_dir(place.join("folder")).unwrap();
    open.until(|shown| {
        let link = shown.row_named(OsStr::new("link")).unwrap();
        shown.get(link).unwrap().kind == Kind::Broken
    });
    fs::write(place.join("one"), "longer").unwrap();
    open.until(|shown| two(shown) == Some((6, 2)));
    fs::hard_link(place.join("one"), place.join("three")).unwrap();
    open.until(|shown| two(shown) == Some((6, 3)));
    fs::remove_file(place.join("three")).unwrap();
    open.until(|shown| two(shown) == Some((6, 2)));
    fs::write(place.join("new"), "").unwrap();
    fs::rename(place.join("new"), place.join("one")).unwrap();
    open.until(|shown| two(shown) == Some((6, 1)));
}

#[test]
fn what_cannot_be_read_says_why() {
    let place = place("cannot");
    fs::write(place.join("file"), "").unwrap();
    for (name, kind) in
        [("missing", std::io::ErrorKind::NotFound), ("file", std::io::ErrorKind::NotADirectory)]
    {
        let mut open = Open::new(&place.join(name), Look::default());
        let shown = open.until(|shown| !matches!(shown.state, State::Reading));
        let State::Failed(error) = &shown.state else { panic!("{:?}", shown.state) };
        assert_eq!(error.kind(), kind);
    }
}

#[test]
fn names_that_are_no_text_keep_their_bytes() {
    let place = place("bytes");
    let name = OsStr::from_bytes(b"caf\xe9.txt");
    fs::write(place.join(name), "").unwrap();
    let mut open = Open::new(&place, Look::default());
    let shown = open.ready();
    let entry = shown.get(0).unwrap();
    assert_eq!(entry.name, name);
    assert!(shown.path_of(&entry).exists());
}

#[test]
fn many_changes_at_once_all_arrive() {
    let place = place("many");
    let mut open = Open::new(&place, Look::default());
    open.ready();
    for n in 0..5000 {
        fs::write(place.join(format!("file {n}")), "").unwrap();
    }
    open.until(|shown| shown.len() == 5000);
    for n in (0..5000).step_by(2) {
        fs::remove_file(place.join(format!("file {n}"))).unwrap();
    }
    let shown = open.until(|shown| shown.len() == 2500);
    let expected: Vec<String> = (1..5000).step_by(2).map(|n| format!("file {n}")).collect();
    assert!(shown.iter().map(|e| e.name.to_str().unwrap()).eq(expected.iter()));
}

/// `cargo test --release --test read -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn how_long_100_000_files_take() {
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join("read-100000");
    if !place.join("done").exists() {
        fs::create_dir_all(&place).unwrap();
        for n in 0..100_000u32 {
            let name = format!(
                "IMG_{:06}.{}",
                n.wrapping_mul(48_271) % 999_983,
                ["jpg", "raw"][n as usize % 2]
            );
            fs::write(place.join(name), &b"0123456789"[..n as usize % 10]).unwrap();
        }
        fs::write(place.join("done"), "").unwrap();
    }
    for _ in 0..3 {
        let began = Instant::now();
        let mut open = Open::new(&place, Look::default());
        let mut line = String::new();
        loop {
            let shown = open.news.recv().unwrap();
            line += &format!("{} rows {:.1?}, ", shown.len(), began.elapsed());
            if matches!(shown.state, State::Ready) {
                break;
            }
        }
        println!("open: {line}");
        for (what, look) in [
            ("filter", Look { filter: "12".into(), ..Look::default() }),
            ("no filter", Look::default()),
            ("by date", Look { sort: Sort::Modified, descending: true, ..Look::default() }),
            ("by size", Look { sort: Sort::Size, ..Look::default() }),
            ("by extension", Look { sort: Sort::Extension, ..Look::default() }),
            ("by name", Look::default()),
        ] {
            let began = Instant::now();
            open.folder.set_look(look.clone());
            open.until(|shown| shown.look == look);
            println!("{what}: {:.1?}", began.elapsed());
        }
        std::thread::sleep(Duration::from_millis(400));
        let began = Instant::now();
        fs::write(place.join("one more"), "").unwrap();
        open.until(|shown| shown.len() == 100_002);
        println!("a new file: {:.1?}", began.elapsed());
        fs::remove_file(place.join("one more")).unwrap();
        open.until(|shown| shown.len() == 100_001);
        let shown = open.last.take();
        let began = Instant::now();
        drop(shown);
        println!("drop: {:.1?}", began.elapsed());
    }
}
