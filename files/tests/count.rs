//! Counting real folders, made for each test in the build folder, with `du` as the yardstick.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use files::read::{Count, Counted, FolderState, Progress, Size};

fn place(name: &str) -> PathBuf {
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("count-{name}"));
    let _ = fs::remove_dir_all(&place);
    fs::create_dir_all(&place).unwrap();
    place
}

fn write(path: PathBuf, len: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; len]).unwrap();
}

struct Open {
    count: Count,
    news: Receiver<Progress>,
}

impl Open {
    fn new(root: &Path) -> Self {
        let (send, news) = channel();
        Self { count: Count::files(root, move |progress| _ = send.send(progress)), news }
    }

    /// Waits until nothing is left to be read.
    fn done(&self) -> Size {
        let until = Instant::now() + Duration::from_secs(20);
        while !self.count.look().progress().is_done() {
            assert!(Instant::now() < until, "still counting");
            let _ = self.news.recv_timeout(Duration::from_millis(20));
        }
        self.count.look().progress().size
    }

    fn again(&self, path: &Path) -> Size {
        self.count.again(path);
        self.done()
    }

    fn size(&self, path: &Path) -> Size {
        let counted = self.count.look();
        counted.folder(counted.find(path).unwrap()).size
    }
}

/// What `du` says of every folder below `root`: the bytes on the disk.
fn du(root: &Path) -> BTreeMap<PathBuf, u64> {
    let said = Command::new("du").args(["-B1", "--"]).arg(root).output().unwrap();
    let said = String::from_utf8(said.stdout).unwrap();
    said.lines()
        .map(|line| line.split_once('\t').unwrap())
        .map(|(disk, path)| (path.into(), disk.parse().unwrap()))
        .collect()
}

/// Every folder in the count with its bytes on the disk, reached from the first one down.
fn every_folder(counted: &Counted<'_>) -> BTreeMap<PathBuf, u64> {
    let (mut all, mut next) = (BTreeMap::new(), vec![Counted::ROOT]);
    while let Some(at) = next.pop() {
        all.insert(counted.path(at), counted.folder(at).size.disk);
        next.extend(counted.folders_in(at).map(|folder| folder.at));
    }
    all
}

#[test]
fn every_folder_has_the_size_du_gives_it() {
    let place = place("du");
    for n in 0..60 {
        write(place.join(format!("a{}/b{}/c/file {n}", n % 3, n % 7)), n * 997);
    }
    fs::create_dir_all(place.join("empty/below")).unwrap();
    symlink("a0", place.join("link to a folder")).unwrap();
    symlink("/", place.join("a1/link to all")).unwrap();
    let sparse = fs::File::create(place.join("a2/sparse")).unwrap();
    sparse.set_len(1 << 30).unwrap();
    let open = Open::new(&place);
    let size = open.done();
    let counted = open.count.look();
    assert_eq!(every_folder(&counted), du(&place));
    assert!(size.bytes > 1 << 30 && size.disk < 1 << 24, "{size:?}");
    // 60 files, 2 links, 1 sparse; 3 + 21 + 21 and the 2 empty ones and the first
    assert_eq!((size.files, size.folders, size.unreadable), (63, 48, 0));
    let a1 = counted.folder(counted.find(&place.join("a1")).unwrap());
    assert_eq!((a1.name.to_str(), a1.state, a1.left), (Some("a1"), FolderState::Read, 0));
    assert_eq!(counted.above(a1.at), Some(Counted::ROOT));
    assert_eq!(counted.above(Counted::ROOT), None);
    assert_eq!(counted.find(&place.join("a1/none")), None);
    assert_eq!(counted.find(Path::new("/")), None);
}

#[test]
fn a_link_is_followed_only_where_it_is_what_was_asked_for() {
    let place = place("link");
    write(place.join("folder/file"), 10);
    write(place.join("other/a"), 100);
    symlink("folder", place.join("link")).unwrap();
    assert_eq!(Open::new(&place.join("link")).done().bytes, 10);
    let open = Open::new(&place);
    // the link itself is as long as what it says
    assert_eq!(open.done().bytes, 116);
    fs::remove_dir_all(place.join("other")).unwrap();
    symlink("folder", place.join("other")).unwrap();
    let size = open.again(&place.join("other"));
    assert_eq!((size.bytes, size.files, size.folders), (22, 3, 2));
}

#[test]
fn the_files_of_a_folder_come_with_their_sizes() {
    let place = place("files");
    write(place.join("small"), 10);
    write(place.join("large"), 100_000);
    write(place.join("below/other"), 5);
    let open = Open::new(&place);
    open.done();
    let counted = open.count.look();
    let mut files: Vec<_> = counted
        .files_in(Counted::ROOT)
        .map(|file| (file.name.to_str().unwrap().to_owned(), file.bytes, file.disk))
        .collect();
    files.sort();
    let disk = |name: &str| fs::metadata(place.join(name)).unwrap().blocks() * 512;
    let expected = [("large".into(), 100_000, disk("large")), ("small".into(), 10, disk("small"))];
    assert_eq!(files, expected);
    drop(counted);

    let (send, news) = channel();
    let count = Count::folders(&place, move |progress| _ = send.send(progress));
    while !news.recv_timeout(Duration::from_secs(20)).unwrap().is_done() {}
    let counted = count.look();
    assert_eq!(counted.files_in(Counted::ROOT).count(), 0);
    assert_eq!(counted.progress().size, open.count.look().progress().size);
}

#[test]
fn a_file_with_several_names_counts_once_and_in_another_place_when_its_first_goes() {
    let place = place("names");
    write(place.join("a/one"), 50_000);
    write(place.join("b/other"), 1);
    write(place.join("c/other"), 1);
    fs::hard_link(place.join("a/one"), place.join("a/again")).unwrap();
    fs::hard_link(place.join("a/one"), place.join("b/two")).unwrap();
    fs::hard_link(place.join("a/one"), place.join("c/three")).unwrap();
    let open = Open::new(&place);
    let size = open.done();
    assert_eq!(size.disk, du(&place)[&place]);
    assert_eq!((size.bytes, size.files), (50_002, 6));
    let elsewhere = |folder: &str| {
        let counted = open.count.look();
        let at = counted.find(&place.join(folder)).unwrap();
        counted.files_in(at).filter(|file| file.counted_elsewhere).count()
    };
    assert_eq!(elsewhere("a") + elsewhere("b") + elsewhere("c"), 3);

    // one that doesn't have it goes, and nothing changes for the others
    let name = ["a/one", "b/two", "c/three"].map(|name| place.join(name));
    let hasnt = name.iter().min_by_key(|path| open.size(path.parent().unwrap()).bytes).unwrap();
    let still = name.iter().find(|name| *name != hasnt).unwrap();
    fs::remove_file(hasnt).unwrap();
    let size = open.again(hasnt.parent().unwrap());
    assert_eq!((size.disk, size.bytes), (du(&place)[&place], 50_002));
    fs::hard_link(still, hasnt).unwrap();
    assert_eq!(open.again(hasnt.parent().unwrap()).bytes, 50_002);

    // whichever of them has it, when it goes the next one has it
    for left in [2, 1] {
        let has = ["a", "b", "c"].map(|name| place.join(name));
        let has = has.iter().filter(|path| path.exists());
        let has = has.max_by_key(|path| open.size(path).bytes).unwrap();
        fs::remove_dir_all(has).unwrap();
        let size = open.again(&place);
        assert_eq!(size.disk, du(&place)[&place], "{left} left");
        assert!(size.bytes >= 50_000, "{left} left: {size:?}");
    }
}

#[test]
fn what_went_and_what_came_is_counted_without_reading_the_rest_again() {
    let place = place("again");
    write(place.join("keep/deep/file"), 5000);
    write(place.join("goes/deep/file"), 7000);
    let open = Open::new(&place);
    open.done();
    // told of what is gone itself, not of the folder it was in
    let keep = open.count.look().find(&place.join("keep/deep")).unwrap();
    let goes = open.count.look().find(&place.join("goes/deep")).unwrap();
    // nobody says that this one changed
    write(place.join("keep/deep/unsaid"), 1);
    fs::remove_dir_all(place.join("goes")).unwrap();
    write(place.join("new/deep/file"), 300);
    let size = open.again(&place.join("goes/deep"));
    assert_eq!((size.bytes, size.files, size.folders), (5300, 2, 5));
    let counted = open.count.look();
    assert_eq!(counted.find(&place.join("keep/deep")), Some(keep));
    assert_eq!(counted.folder(goes).state, FolderState::Gone);
    assert_eq!(counted.find(&place.join("goes")), None);
    drop(counted);
    open.count.all_again(&place.join("keep"));
    assert_eq!(open.done().bytes, 5301);
    assert_eq!(open.count.look().progress().size.disk, du(&place)[&place]);
}

#[test]
fn what_cannot_be_read_is_said() {
    let old = Path::new(env!("CARGO_TARGET_TMPDIR")).join("count-closed/closed");
    let _ = fs::set_permissions(old, fs::Permissions::from_mode(0o700));
    let place = place("closed");
    let closed = place.join("closed");
    write(closed.join("file"), 10);
    write(place.join("open/file"), 10);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&closed).is_ok() {
        return; // root may read everything
    }
    let open = Open::new(&place);
    let size = open.done();
    assert_eq!((size.unreadable, size.files, size.folders), (1, 1, 3));
    let counted = open.count.look();
    let state = |path: &Path| counted.folder(counted.find(path).unwrap()).state;
    assert_eq!(state(&closed), FolderState::Unreadable);
    assert_eq!(state(&place.join("open")), FolderState::Read);
    drop(counted);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(open.again(&closed).unreadable, 0);

    // the names can be read, and nothing more
    write(closed.join("below/file"), 10);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o400)).unwrap();
    let size = open.again(&closed);
    fs::set_permissions(&closed, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!((size.unreadable, size.files, size.folders), (2, 2, 4));

    let none = Open::new(&place.join("none"));
    assert_eq!(none.done().unreadable, 1);
    assert_eq!(none.count.look().folder(Counted::ROOT).state, FolderState::Unreadable);
}

/// Mounts need a name space of their own, so the test runs itself again in one.
#[test]
fn what_is_mounted_below_is_named_and_not_counted() {
    const INSIDE: &str = "FILES_TEST_MOUNTED";
    let Some(place) = std::env::var_os(INSIDE).map(PathBuf::from) else {
        let place = place("mounted");
        write(place.join("real/file"), 9000);
        write(place.join("real/over"), 1);
        fs::create_dir(place.join("mounted")).unwrap();
        let script = "mount --bind \"$1/real\" \"$1/mounted\" && \
                      mount --bind \"$1/real/file\" \"$1/real/over\" && exec \"$0\" --exact \
                      what_is_mounted_below_is_named_and_not_counted";
        let run = Command::new("unshare")
            .args(["--user", "--map-root-user", "--mount", "sh", "-c", script])
            .arg(std::env::current_exe().unwrap())
            .arg(&place)
            .env(INSIDE, &place)
            .output();
        match run {
            Ok(run) if String::from_utf8_lossy(&run.stdout).contains("running 1 test") => {
                assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stdout));
            }
            other => eprintln!("not tested, no mounting here: {other:?}"),
        }
        return;
    };
    let open = Open::new(&place);
    let size = open.done();
    assert_eq!((size.bytes, size.files, size.folders), (9000, 2, 3));
    let counted = open.count.look();
    let mounted = counted.folder(counted.find(&place.join("mounted")).unwrap());
    assert_eq!((mounted.state, mounted.size.disk), (FolderState::Mount, 0));
    drop(counted);
    // but asked for itself it is counted
    assert_eq!(Open::new(&place.join("mounted")).done().files, 2);
}

#[test]
fn while_it_counts_the_sizes_grow_and_fit_together() {
    let place = place("grows");
    for n in 0..2000 {
        write(place.join(format!("{}/{}/{n}/file", n % 10, n % 100)), 100);
    }
    let mut seen = 0;
    for _ in 0..5 {
        let open = Open::new(&place);
        let mut last = Size::default();
        loop {
            let counted = open.count.look();
            let Progress { size, left } = counted.progress();
            assert!(size.disk >= last.disk && size.files >= last.files);
            let below: Vec<_> = counted.folders_in(Counted::ROOT).collect();
            // the first folder has no files, only its own room
            assert_eq!(size.files, below.iter().map(|folder| folder.size.files).sum::<u64>());
            let read = below.iter().map(|folder| folder.left).sum::<u32>();
            assert_eq!(left, read + u32::from(below.is_empty() && left > 0));
            last = size;
            if left == 0 {
                break;
            }
            seen += u32::from(size.files > 0);
            drop(counted);
            std::thread::sleep(Duration::from_micros(200));
        }
        assert_eq!((last.files, last.bytes), (2000, 200_000));
    }
    assert!(seen > 5, "looked at only {seen} times while it counted");
}

#[test]
fn a_count_let_go_of_ends() {
    let place = place("ends");
    for n in 0..300 {
        write(place.join(format!("{}/{n}/file", n % 10)), 1);
    }
    let (send, news) = channel();
    drop(Count::files(&place, move |progress| _ = send.send(progress)));
    assert!(news.iter().all(|progress| !progress.is_done()), "it went on to the end");
    for wait in [0, 1, 5, 200] {
        let alive = Arc::new(());
        let held = alive.clone();
        let count = Count::files(&place, move |_| _ = &held);
        let clone = count.clone();
        drop(count);
        std::thread::sleep(Duration::from_millis(wait));
        assert_eq!(Arc::strong_count(&alive), 2, "the clone is still there");
        drop(clone);
        let until = Instant::now() + Duration::from_secs(10);
        while Arc::strong_count(&alive) > 1 {
            assert!(Instant::now() < until, "its threads are still there");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn a_stopped_count_keeps_what_it_has_and_reads_only_what_it_is_asked_for() {
    let place = place("stops");
    for n in 0..3000 {
        write(place.join(format!("{}/{}/{n}/file", n % 10, n % 100)), 100);
    }
    let whole = du(&place);
    let waiting = |counted: &Counted<'_>| {
        let mut waiting = 0;
        let mut next = vec![Counted::ROOT];
        while let Some(at) = next.pop() {
            waiting += u32::from(counted.folder(at).state == FolderState::Waiting);
            next.extend(counted.folders_in(at).map(|folder| folder.at));
        }
        waiting
    };
    let mut cut = 0;
    for round in 0..30 {
        let alive = Arc::new(());
        let held = alive.clone();
        let count = Count::files(&place, move |_| _ = &held);
        std::thread::sleep(Duration::from_micros(150 * round));
        count.stop();
        let Progress { size, left } = count.look().progress();
        // it says how much is missing, and that nothing more comes
        assert_eq!(left, waiting(&count.look()));
        std::thread::sleep(Duration::from_millis(5));
        assert_eq!(count.look().progress().size, size);
        if left == 0 {
            continue;
        }
        cut += u32::from(size.files > 0);

        let open = Open { count, news: channel().1 };
        let wait = |left: u32| {
            let until = Instant::now() + Duration::from_secs(20);
            while open.count.look().progress().left != left {
                assert!(Instant::now() < until, "{left} should be left");
                std::thread::sleep(Duration::from_micros(200));
            }
        };
        // a folder read before is read again, and what was left stays so
        let known = {
            let counted = open.count.look();
            let of = |at| counted.folders_in(at).find(|below| below.state == FolderState::Read);
            of(Counted::ROOT).and_then(|top| of(top.at)).map(|folder| counted.path(folder.at))
        };
        if let Some(known) = known {
            write(known.join("new/file"), 7);
            open.count.again(&known);
            std::thread::sleep(Duration::from_millis(5));
            wait(left);
            let counted = open.count.look();
            let new = counted.folder(counted.find(&known.join("new")).unwrap());
            assert_eq!((new.state, new.size.bytes), (FolderState::Read, 7));
            assert_eq!(counted.progress().size.files, size.files + 1);
            drop(counted);
            fs::remove_dir_all(known.join("new")).unwrap();
        }
        // asked for all at once after a stop, and stopped again in between
        open.count.all_again(&place);
        open.count.stop();
        open.count.all_again(&place);
        wait(0);
        assert_eq!(every_folder(&open.count.look()), whole, "round {round}");
        assert_eq!(waiting(&open.count.look()), 0);
        drop(open);
        let until = Instant::now() + Duration::from_secs(10);
        while Arc::strong_count(&alive) > 1 {
            assert!(Instant::now() < until, "its threads are still there");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert!(cut > 5, "only {cut} were stopped half way");
}

/// Folders and files come, go and move while it counts; what it was told of, it gets right.
#[test]
fn after_any_changes_it_says_what_a_new_count_says() {
    let mut seed = 0x9e37_79b9_u64;
    let mut random = move |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (seed >> 33) as usize % below
    };
    for round in 0..12 {
        let place = place(&format!("any-{round}"));
        // what a stop leaves unread is read only when all is
        let stops = round % 2 == 1;
        let mut folders = vec![place.clone()];
        let mut files = Vec::new();
        let open = Open::new(&place);
        for step in 0..150 {
            let folder = folders[random(folders.len())].clone();
            let new = folder.join(format!("{step}"));
            let mut told = vec![folder];
            match random(10) {
                0..=2 => {
                    fs::create_dir(&new).unwrap();
                    folders.push(new);
                }
                3..=5 => {
                    write(new.clone(), random(20_000));
                    files.push(new);
                }
                6 if !files.is_empty() => {
                    let old: PathBuf = files[random(files.len())].clone();
                    fs::hard_link(&old, &new).unwrap();
                    told.push(old.parent().unwrap().into());
                    files.push(new);
                }
                7 if !files.is_empty() => {
                    let old = files.swap_remove(random(files.len()));
                    fs::rename(&old, &new).unwrap();
                    told.push(old.parent().unwrap().into());
                    files.push(new);
                }
                8 if folders.len() > 6 => {
                    let old = folders.swap_remove(1 + random(folders.len() - 1));
                    // the names left may each be the only one of its file now
                    told.extend(files.iter().map(|file| file.parent().unwrap().into()));
                    fs::remove_dir_all(&old).unwrap();
                    told.push(old.parent().unwrap().into());
                    folders.retain(|path| !path.starts_with(&old));
                    files.retain(|path| !path.starts_with(&old));
                }
                _ => {}
            }
            told.iter().for_each(|path| open.count.again(path));
            if stops && step % 7 == 3 {
                open.count.stop();
                told.iter().for_each(|path| open.count.again(path));
            }
            if step % 50 == 20 {
                if stops {
                    open.count.all_again(&place);
                }
                open.done();
            }
        }
        if stops {
            open.count.all_again(&place);
        }
        let size = open.done();
        let anew = Open::new(&place);
        assert_eq!(size, anew.done(), "round {round}");
        assert_eq!(size.disk, du(&place)[&place], "round {round}");
        let all = every_folder(&open.count.look());
        assert!(all.keys().eq(every_folder(&anew.count.look()).keys()), "round {round}");
        assert!(all.keys().eq(du(&place).keys()), "round {round}");
    }
}

/// `cargo test --release --test count -- --ignored --nocapture`, after the one of `search`
#[test]
#[ignore = "a measurement, not a check"]
fn how_long_300_000_files_take() {
    let place = Path::new(env!("CARGO_TARGET_TMPDIR")).join("search-300000");
    for _ in 0..3 {
        let began = Instant::now();
        let said = du(&place);
        let took = began.elapsed();
        println!("du: {} folders, {} bytes, {took:.1?}", said.len(), said[&place]);
        for files in [false, true] {
            let (send, news) = channel();
            let send = move |progress| _ = send.send(progress);
            let began = Instant::now();
            let count = match files {
                true => Count::files(&place, send),
                false => Count::folders(&place, send),
            };
            let mut first = None;
            while !news.recv().unwrap().is_done() {
                first.get_or_insert(began.elapsed());
            }
            println!("files kept {files}: first {first:.1?}, all {:.1?}", began.elapsed());
            println!("  {:?}", count.look().progress().size);
            let began = Instant::now();
            count.again(&place.join("0"));
            while !news.recv().unwrap().is_done() {}
            println!("  one again {:.1?}", began.elapsed());
            let began = Instant::now();
            drop(count);
            println!("  dropped {:.1?}", began.elapsed());
        }
    }
}
