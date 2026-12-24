use super::edit::Quality;
use super::*;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::current_exe().unwrap().with_file_name(format!("xlip-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A clip of moving noise, a key picture every half second.
fn clip(dir: &Path, seconds: u32, sound: bool) -> PathBuf {
    let path = dir.join("Game 2026-12-24 09-05-07.mp4");
    let mut make = command("ffmpeg");
    make.args(["-loglevel", "error", "-f", "lavfi", "-i", &format!("testsrc2=s=640x400:r=60:d={seconds}")]);
    if sound {
        make.args(["-f", "lavfi", "-i", &format!("sine=d={seconds}")]);
    }
    make.args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "30", "-b:v", "8M"]).arg(&path);
    assert!(make.status().unwrap().success());
    path
}

fn make(path: &Path, edit: &Edit, to: &Path) -> Source {
    let of = probe(path).unwrap();
    copy(path, edit, &of, to, &AtomicBool::new(false), |_| ()).unwrap();
    probe(to).unwrap()
}

#[test]
fn a_copy_is_cut_slowed_shrunk_and_leaves_the_clip_alone() {
    let dir = dir("copy");
    let path = clip(&dir, 3, true);
    let before = std::fs::read(&path).unwrap();
    let of = probe(&path).unwrap();
    assert!((of.w, of.h, of.sound) == (640, 400, true) && (of.length - 3.0).abs() < 0.1, "{of:?}");
    let mut edit = Edit::none(&of);
    assert!(edit.cut(1.0, 2.0));
    edit.speed = 0.5;
    edit.height = Some(200);
    edit.rate = 30;
    let to = dir.join("Shared/a.mp4");
    let made = make(&path, &edit, &to);
    assert_eq!((made.w, made.h, made.sound), (320, 200, true));
    assert!((made.length - 4.0).abs() < 0.15, "{made:?}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::read_dir(dir.join("Shared")).unwrap().count(), 1, "no part is left");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_wanted_size_is_not_gone_over() {
    let dir = dir("size");
    let path = clip(&dir, 4, false);
    let mut edit = Edit::none(&probe(&path).unwrap());
    edit.quality = Quality::Megabytes(1);
    let made = make(&path, &edit, &dir.join("b.mp4"));
    assert!((100_000..=1_000_000).contains(&made.bytes), "{}", made.bytes);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clip_is_looked_at_and_played_over_a_cut() {
    let dir = dir("play");
    let path = clip(&dir, 2, false);
    let of = probe(&path).unwrap();
    assert_eq!(still(&path, 1.0, STILL).unwrap().len(), (STILL.0 * STILL.1 * 4) as usize);
    assert!(strip(&path, &of).is_some());
    let worker = Worker::spawn().unwrap();
    let mut edit = Edit::none(&of);
    edit.cut(0.2, 1.8);
    let turn = worker.play(path, &edit, 0.0, (64, 40), false);
    let start = Instant::now();
    let mut places = Vec::new();
    'all: while start.elapsed() < Duration::from_secs(5) {
        for done in worker.take() {
            match done {
                Done::Frame { turn: of, at, px } => {
                    assert!(of == turn && px.len() == 64 * 40);
                    places.push(at);
                }
                Done::Played { .. } => break 'all,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!((10..=13).contains(&places.len()), "{places:?}");
    assert!(places.iter().all(|&p| !(0.21..1.79).contains(&p)), "{places:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_is_kept_of_a_clip_comes_back_and_half_of_it_does_not() {
    let of = Source { length: 29.5, w: 2560, h: 1600, sound: true, bytes: 9 };
    let still = vec![7u8; (STILL.0 * STILL.1 * 4) as usize];
    let all = pack(&of, &still);
    assert_eq!(unpack(&all), Some((of, &still[..])));
    assert_eq!(unpack(&all[..all.len() - 1]), None);
    assert_eq!(unpack(&[]), None);
}

#[test]
fn the_newest_clip_is_first_and_links_and_others_are_none() {
    let dir = dir("list");
    for (name, age) in [("old.mp4", 50), ("new.mp4", 5), ("a.part", 1), ("b.txt", 1)] {
        let file = std::fs::File::create(dir.join(name)).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(age)).unwrap();
    }
    std::os::unix::fs::symlink(dir.join("b.txt"), dir.join("link.mp4")).unwrap();
    let clips = list(&dir, &["old.mp4".to_string()].into());
    let named: Vec<_> = clips.iter().map(|c| (c.path.file_name().unwrap().to_str().unwrap(), c.starred)).collect();
    assert_eq!(named, [("new.mp4", false), ("old.mp4", true)]);
    let _ = std::fs::remove_dir_all(dir);
}
