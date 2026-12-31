use std::process::Stdio;
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};

use super::*;

/// A folder of the test's own under the build folder, gone when dropped.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name =
            format!("thumbs-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders").join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn thumbs(&self) -> Thumbs {
        Thumbs::new(&self.0.join("cache"))
    }

    /// A picture ffmpeg makes, of `w` by `h` pixels.
    fn picture(&self, name: &str, w: i32, h: i32) -> PathBuf {
        let path = self.0.join(name);
        let made = Command::new("ffmpeg")
            .args(["-v", "error", "-f", "lavfi", "-i", &format!("testsrc=s={w}x{h}")])
            .args(["-frames:v", "1", "-y"])
            .arg(&path)
            .stdin(Stdio::null())
            .status();
        assert!(made.is_ok_and(|status| status.success()), "ffmpeg makes the test's pictures");
        path
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        _ = fs::remove_dir_all(&self.0);
    }
}

fn files(folder: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(folder) else { return Vec::new() };
    entries.map(|entry| entry.unwrap().path()).collect()
}

#[test]
fn addresses_are_written_as_everybody_writes_them() {
    let of = |path: &[u8]| uri(Path::new(std::ffi::OsStr::from_bytes(path)));
    assert_eq!(of(b"/home/jens/photos/me.png"), "file:///home/jens/photos/me.png");
    assert_eq!(
        of("/a b/\u{fc}#?%;[1].txt".as_bytes()),
        "file:///a%20b/%C3%BC%23%3F%25%3B%5B1%5D.txt"
    );
    assert_eq!(of(b"/not text \xff"), "file:///not%20text%20%FF");
    assert_eq!(of(b"/it's (a) $5 & more, ok!"), "file:///it's%20(a)%20$5%20&%20more,%20ok!");
}

#[test]
fn a_picture_is_made_once_and_kept() {
    let folder = Folder::new();
    let (thumbs, file) = (folder.thumbs(), folder.picture("a b.jpg", 640, 320));
    assert!(thumbs.cached(&file, Edge::Normal).is_none());
    let made = thumbs.get(&file, "image/jpeg", Edge::Normal, &Cancel::default()).unwrap();
    assert_eq!(made.size, Size::new(128, 64));

    let kept = files(&folder.0.join("cache/thumbnails/normal"));
    assert_eq!(kept.len(), 1, "no part of a file is left beside it");
    assert_eq!(fs::metadata(&kept[0]).unwrap().mode() & 0o777, 0o600);
    assert_eq!(fs::metadata(kept[0].parent().unwrap()).unwrap().mode() & 0o777, 0o700);
    let png = fs::read(&kept[0]).unwrap();
    assert_eq!(png::mark(&png, "Thumb::URI"), Some(uri(&file).as_bytes()));

    let again = thumbs.cached(&file, Edge::Normal).unwrap();
    assert_eq!(again.png, made.png);
    // a small one doesn't stand for a large one, a large one does for a small one
    assert!(thumbs.cached(&file, Edge::Large).is_none());
    thumbs.get(&file, "image/jpeg", Edge::Large, &Cancel::default()).unwrap();
    fs::remove_file(&kept[0]).unwrap();
    assert_eq!(thumbs.cached(&file, Edge::Normal).unwrap().size, Size::new(256, 128));
}

#[test]
fn a_changed_file_gets_a_new_picture() {
    let folder = Folder::new();
    let (thumbs, file) = (folder.thumbs(), folder.picture("a.png", 300, 300));
    thumbs.get(&file, "image/png", Edge::Normal, &Cancel::default()).unwrap();
    let before = std::time::SystemTime::now() - Duration::from_secs(1000);
    File::options().write(true).open(&file).unwrap().set_modified(before).unwrap();
    assert!(thumbs.cached(&file, Edge::Normal).is_none());
}

#[test]
fn a_small_picture_stays_as_small_as_it_is() {
    let folder = Folder::new();
    let file = folder.picture("a.png", 20, 10);
    let made = folder.thumbs().get(&file, "image/png", Edge::Large, &Cancel::default()).unwrap();
    assert_eq!(made.size, Size::new(20, 10));
}

#[test]
fn what_failed_is_not_tried_again_until_the_file_changes() {
    let folder = Folder::new();
    let file = folder.0.join("broken.png");
    fs::write(&file, b"\x89PNG\r\n\x1a\nand then nothing").unwrap();
    let thumbs = folder.thumbs();
    let get = || thumbs.get(&file, "image/png", Edge::Normal, &Cancel::default());
    assert!(matches!(get(), Err(Failed::Because(_))));
    let marks = files(&thumbs.failures());
    assert_eq!(marks.len(), 1);
    assert_eq!(png::size(&fs::read(&marks[0]).unwrap()), Some(Size::new(1, 1)));
    let started = Instant::now();
    assert!(matches!(get(), Err(Failed::Because(_))));
    assert!(started.elapsed() < Duration::from_millis(20), "it started a program again");

    let before = std::time::SystemTime::now() - Duration::from_secs(1000);
    fs::copy(folder.picture("good.png", 40, 40), &file).unwrap();
    File::options().write(true).open(&file).unwrap().set_modified(before).unwrap();
    assert_eq!(get().unwrap().size, Size::new(40, 40));
}

#[test]
fn what_only_came_between_is_tried_again() {
    let folder = Folder::new();
    let (thumbs, file) = (folder.thumbs(), folder.picture("good.png", 40, 40));
    let (name, about) = (Name::of(&file).unwrap(), fs::metadata(&file).unwrap());
    let slow = Err(Failed::Hindered("ffmpeg took too long".into()));
    let said = thumbs.take_in(&file, &name, &about, Edge::Normal, slow);
    assert!(matches!(said, Err(Failed::Hindered(_))));
    assert!(!thumbs.has_failed(&name, about.mtime()));
    let made = thumbs.get(&file, "image/png", Edge::Normal, &Cancel::default());
    assert_eq!(made.unwrap().size, Size::new(40, 40));
}

#[test]
fn given_up_leaves_no_trace() {
    let folder = Folder::new();
    let (thumbs, file) = (folder.thumbs(), folder.picture("a.png", 300, 300));
    let cancel = Cancel::default();
    cancel.cancel();
    let got = thumbs.get(&file, "image/png", Edge::Normal, &cancel);
    assert!(matches!(got, Err(Failed::Cancelled)));
    assert!(!folder.0.join("cache").exists());
}

#[test]
fn the_cache_makes_no_pictures_of_its_own_pictures() {
    let folder = Folder::new();
    let thumbs = folder.thumbs();
    let file = folder.picture("a.png", 300, 300);
    thumbs.get(&file, "image/png", Edge::Large, &Cancel::default()).unwrap();
    let own = files(&folder.0.join("cache/thumbnails/large")).remove(0);
    thumbs.get(&own, "image/png", Edge::Normal, &Cancel::default()).unwrap();
    assert!(!folder.0.join("cache/thumbnails/normal").exists());
}

#[test]
fn only_so_many_at_a_time() {
    let turns = Turns::new(3);
    let first = turns.take(1, &Cancel::default()).unwrap();
    let cancel = Cancel::default();
    std::thread::scope(|scope| {
        let second = scope.spawn(|| turns.take(3, &cancel).is_ok());
        cancel.cancel();
        assert!(!second.join().unwrap());
    });
    let given_up = Cancel::default();
    given_up.cancel();
    assert!(turns.take(1, &given_up).is_err(), "also where there is room");
    let large = turns.take(2, &Cancel::default()).unwrap();
    assert_eq!(*turns.free.lock().unwrap(), 0);
    drop((first, large));
    // more than there are is all of them, and all come back
    for _ in 0..2 {
        assert_eq!(turns.take(100, &Cancel::default()).unwrap().1, 3);
    }
}

#[test]
fn a_large_picture_takes_the_turns_of_several() {
    let folder = Folder::new();
    let header = |w: u32, h: u32| {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend([w.to_be_bytes(), h.to_be_bytes()].concat());
        png.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
        png.extend(b"\0\0\0\0IDAT");
        png
    };
    let turns = |w, h| {
        let file = folder.0.join("a.png");
        std::fs::write(&file, header(w, h)).unwrap();
        turns_for(&file, Kind::Picture(Format::Png))
    };
    assert_eq!((turns(6000, 4000), turns(12000, 9000), turns(u32::MAX, 1)), (1, 4, 135));
    let film = folder.0.join("a.mp4");
    std::fs::write(&film, b"").unwrap();
    assert_eq!(turns_for(&film, Kind::Video(Format::Mp4)), 2);
}
