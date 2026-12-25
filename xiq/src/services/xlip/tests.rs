use super::edit::Quality;
use super::*;
use std::sync::Mutex;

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

/// All that the programs of a player show, one after the other.
fn played(programs: Vec<(Vec<String>, Option<u64>)>) -> Vec<u8> {
    let show = |(args, _)| {
        let mut play = command("ffmpeg");
        play.args::<Vec<String>, _>(args);
        output(play).unwrap()
    };
    programs.into_iter().flat_map(show).collect()
}

#[test]
fn a_copy_is_cut_slowed_shrunk_and_leaves_the_clip_alone() {
    let dir = dir("copy");
    let path = clip(&dir, 3, true);
    let before = std::fs::read(&path).unwrap();
    let of = probe(&path).unwrap();
    assert!((of.w, of.h, of.tracks.len()) == (640, 400, 1) && (of.length - 3.0).abs() < 0.1, "{of:?}");
    let mut edit = Edit::none(&of);
    assert!(edit.cut(1.0, 2.0));
    edit.speed = 0.5;
    edit.height = Some(200);
    edit.rate = 30;
    let to = dir.join("Shared/a.mp4");
    let made = make(&path, &edit, &to);
    assert_eq!((made.w, made.h, made.tracks.len()), (320, 200, 1));
    assert!((made.length - 4.0).abs() < 0.15, "{made:?}");
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::read_dir(dir.join("Shared")).unwrap().count(), 1, "no part is left");
    let _ = std::fs::remove_dir_all(dir);
}

/// The pictures of `path` that differ from the one before.
fn new_pictures(path: &Path) -> usize {
    let mut ask = command("ffmpeg");
    ask.args(["-loglevel", "error", "-i"]).arg(path).args(["-vf", "scale=64:40,format=gray", "-f", "rawvideo", "pipe:1"]);
    let all = output(ask).unwrap();
    let pictures = all.as_chunks::<{ 64 * 40 }>().0;
    // One that is there twice is not quite the same once it was encoded.
    let other = |w: &&[[u8; 64 * 40]]| w[0].iter().zip(&w[1]).any(|(a, b)| a.abs_diff(*b) > 24);
    pictures.windows(2).filter(other).count() + 1
}

#[test]
fn a_clip_of_120_pictures_a_second_keeps_them_and_has_twice_as_many_to_be_slow_with() {
    let dir = dir("fast");
    // A bar that is somewhere else in each picture.
    let made_of = |name: &str, rate: u32| {
        let path = dir.join(name);
        let mut make = command("ffmpeg");
        make.args(["-loglevel", "error", "-f", "lavfi", "-i", &format!("nullsrc=s=320x200:r={rate}:d=1,geq=lum='if(lt(mod(X+N*20,320),40),235,16)':cb=128:cr=128")]);
        make.args(["-c:v", "libx264", "-preset", "ultrafast", "-b:v", "8M"]).arg(&path);
        assert!(make.status().unwrap().success());
        (probe(&path).unwrap(), path)
    };
    let ((of, path), (usual, other)) = (made_of("a.mp4", 120), made_of("b.mp4", 60));
    assert_eq!((of.rate, usual.rate), (120, 60));
    let mut edit = Edit::none(&of);
    assert!(edit.rate == 120 && Edit::none(&usual).rate == 60);
    assert!(edit.cut(0.4, 0.6));
    let made = make(&path, &edit, &dir.join("cut.mp4"));
    assert!(made.rate == 120 && (made.length - 0.8).abs() < 0.05, "{made:?}");
    // Joined with one of 60, half as fast and with 60 a second, each picture
    // of the first is there once.
    let mut edit = Edit { rate: 60, ..Edit::none(&of) };
    assert!(edit.append((&path, &of), &other, &usual));
    assert_eq!(edit.together(&of).rate, 120);
    edit.speed = 0.5;
    edit.end = 1.0;
    let to = dir.join("slow.mp4");
    let made = make(&path, &edit, &to);
    assert!(made.rate == 60 && (made.length - 2.0).abs() < 0.05, "{made:?}");
    assert!(new_pictures(&to) >= 115, "{}", new_pictures(&to));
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
    let worker = Worker::spawn().unwrap();
    let mut edit = Edit::none(&of);
    edit.cut(0.2, 1.8);
    let turn = worker.play(Play { path, of, edit, at: 0.0, size: (64, 40), quiet: true }, false);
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
fn pictures_for_the_timeline_come_one_by_one_from_anywhere_in_a_clip() {
    let dir = dir("film");
    let path = clip(&dir, 2, false);
    let worker = Worker::spawn().unwrap();
    // All of it, as close as it gets, and to the very end. What is asked for
    // last is all that is told to its end.
    for (apart, first, count) in [(0.25, 0, 8), (1.0 / 32.0, 16, 8), (1.0 / 32.0, 56, 8), (1.0, 0, 2)] {
        let turn = worker.film(Stills { path: path.clone(), apart, first, count });
        let (start, mut there, mut over) = (Instant::now(), Vec::new(), false);
        while !over && start.elapsed() < Duration::from_secs(5) {
            for done in worker.take() {
                match done {
                    Done::Still { turn: of, n, px } => {
                        assert!(of == turn && px.len() == (film::SMALL.0 * film::SMALL.1) as usize);
                        there.push(n);
                    }
                    Done::Stills { turn: of } => over = of == turn,
                    _ => {}
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(over);
        assert_eq!(there, (first..first + count).collect::<Vec<_>>(), "{apart}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clip_of_30_pictures_a_second_is_copied_with_each_there_once() {
    let dir = dir("slow");
    let (path, to) = (dir.join("a.mp4"), dir.join("b.mp4"));
    let mut make_it = command("ffmpeg");
    make_it.args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc=s=320x200:r=30:d=1", "-c:v", "libx264", "-preset", "ultrafast"]).arg(&path);
    assert!(make_it.status().unwrap().success());
    let of = probe(&path).unwrap();
    let edit = Edit::none(&of);
    assert_eq!((of.rate, edit.rate), (30, 30));
    assert_eq!(make(&path, &edit, &to).rate, 30);
    // Late pictures make it a little less; films and what is odd are as they were.
    let taken = [28.9, 30.0, 24.0, 25.0, 27.0, 45.0, 59.4, 118.0, f64::NAN, f64::INFINITY].map(recorded_at);
    assert_eq!(taken, [30, 30, 60, 60, 60, 60, 60, 120, 60, 60]);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_is_kept_of_a_clip_comes_back_and_half_of_it_does_not() {
    let of = Source { length: 29.5, w: 2560, h: 1600, tracks: vec!["A game".into(), "Discord".into()], all: true, mixed: false, plain: true, rate: 120, bytes: 9 };
    let still = vec![7u8; (STILL.0 * STILL.1 * 4) as usize];
    for (rate, plain) in RECORDED.into_iter().flat_map(|r| [(r, false), (r, true)]) {
        let of = Source { rate, plain, ..of.clone() };
        assert_eq!(unpack(&pack(&of, &still)), Some((of, &still[..])));
    }
    let all = pack(&of, &still);
    // As an older xiq wrote it, whether with sound or not.
    for old in [0u8, 1, 8, 15, 28, 255] {
        let mut all = all.clone();
        all[24] = old;
        assert_eq!(unpack(&all), None);
    }
    let sound = Source { w: 0, h: 0, mixed: true, ..of };
    let wave = [1u8; WAVE * 4];
    assert_eq!(unpack(&pack(&sound, &wave)), Some((sound, &wave[..])));
    assert_eq!(unpack(&all[..all.len() - 1]), None);
    assert_eq!(unpack(&[]), None);
}

#[test]
fn the_newest_clip_is_first_and_links_and_others_are_none() {
    let dir = dir("list");
    for (name, age) in [("old.mp4", 50), ("new.mp4", 5), ("a.part", 1), ("b.txt", 1), ("cut.recording", 2), ("now.recording", 3)] {
        let file = std::fs::File::create(dir.join(name)).unwrap();
        file.set_modified(std::time::SystemTime::now() - Duration::from_secs(age)).unwrap();
    }
    std::os::unix::fs::symlink(dir.join("b.txt"), dir.join("link.mp4")).unwrap();
    // One is still being written, the other was left by a recorder that is gone.
    let writing = std::fs::File::open(dir.join("now.recording")).unwrap();
    writing.try_lock().unwrap();
    let clips = list(&dir, &["old.mp4".to_string()].into());
    let named: Vec<_> = clips.iter().map(|c| (c.path.file_name().unwrap().to_str().unwrap(), c.starred)).collect();
    assert_eq!(named, [("cut.mp4", false), ("new.mp4", false), ("old.mp4", true)]);
    assert!(dir.join("now.recording").exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// How loud a copy is, as ffmpeg measures it at `hertz` alone.
fn loud(path: &Path, hertz: u32) -> f64 {
    let mut ask = Command::new("ffmpeg");
    ask.args(["-hide_banner", "-nostdin", "-i"]).arg(path);
    ask.args(["-af", &format!("bandpass=f={hertz}:w=20,bandpass=f={hertz}:w=20,volumedetect"), "-f", "null", "-"]);
    let said = String::from_utf8(ask.output().unwrap().stderr).unwrap();
    let mean = said.split("mean_volume: ").nth(1).unwrap().split(' ').next().unwrap();
    mean.parse().unwrap()
}

#[test]
fn a_copy_has_the_voices_that_are_on_each_as_loud_as_it_is_set() {
    let dir = dir("voices");
    let path = dir.join("Game 2026-12-24 09-05-07.mov");
    let mut make_it = command("ffmpeg");
    make_it.args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=320x200:r=60:d=2"]);
    for hertz in [400, 1000, 2500] {
        make_it.args(["-f", "lavfi", "-i", &format!("sine=f={hertz}:d=2:r=48000")]);
    }
    make_it.args(["-map", "0", "-map", "1", "-map", "2", "-map", "3", "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "pcm_s16le", "-ac", "2"]).arg(&path);
    assert!(make_it.status().unwrap().success());
    let of = probe(&path).unwrap();
    assert!(of.plain && of.tracks.len() == 3, "{of:?}");
    let waves = sound::listen(&path, &of, false).waves;
    // An eighth of the loudest there is, in every part.
    assert!(waves.len() == 3 && waves.iter().flatten().all(|w| (0.4..0.7).contains(w)), "{waves:?}");
    let mut edit = Edit::none(&of);
    edit.voices[1] = voice::Voice { volume: 50, ..Default::default() };
    for speed in [1.0, 2.0] {
        edit.speed = speed;
        let to = dir.join(format!("{speed}.mp4"));
        let made = make(&path, &edit, &to);
        assert!(made.tracks.len() == 1 && !made.plain, "{made:?}");
        let (game, half, off) = (loud(&to, 400), loud(&to, 1000), loud(&to, 2500));
        assert!((game - half - 6.0).abs() < 2.0, "{speed}: {game} {half}");
        assert!(game - off > 30.0, "{speed}: {game} {off}");
    }
    // The game's falls silent for the second half; the other goes on.
    edit.speed = 1.0;
    edit.voices[0].put(voice::Part { from: 1.0, to: 2.0, percent: 0, fade: 0 });
    let to = dir.join("quiet.mp4");
    make(&path, &edit, &to);
    assert!((loud(&to, 400) - loud(&to, 1000) - 3.0).abs() < 2.0, "{} {}", loud(&to, 400), loud(&to, 1000));
    // Faded out over all of it, it has a third of the strength it had.
    edit.voices[0] = voice::Voice { parts: vec![voice::Part { from: 0.001, to: of.length, percent: 0, fade: 50 }], ..Default::default() };
    let to = dir.join("faded.mp4");
    make(&path, &edit, &to);
    assert!((loud(&to, 400) - loud(&to, 1000) - 6.0 + 4.8).abs() < 1.5, "{} {}", loud(&to, 400), loud(&to, 1000));
    edit.speed = 2.0;
    // Half a second of it slowed to a quarter, seen and heard as long.
    let paced = Edit { speed: 1.0, ..edit.clone() };
    let mut paced = Edit { cuts: Vec::new(), ..paced };
    paced.pace(0.5, 1.0, 0.25);
    let made = make(&path, &paced, &dir.join("paced.mp4"));
    assert!((made.length - 3.5).abs() < 0.1 && made.tracks.len() == 1, "{made:?}");
    let mut read = command("ffmpeg");
    read.args(edit.hearing(&of, &path, 0.5, 3)).stdout(Stdio::piped());
    // Three pairs of channels, twice as fast from half a second on.
    let bytes = output(read).unwrap().len() as f64;
    assert!((bytes / (48_000.0 * 12.0) - 0.75).abs() < 0.05, "{bytes}");
    let _ = std::fs::remove_dir_all(dir);
}

/// How strong `heard`, two channels a sample, is in the second it would at `t`.
fn strong(heard: &[i16], t: f64) -> f64 {
    let part = &heard[(t * 96_000.0) as usize..][..19_200];
    10.0 * (part.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / part.len() as f64).log10()
}

#[test]
fn joined_clips_are_equally_loud_in_the_copy_and_while_it_plays() {
    let dir = dir("even");
    let files = [4.0, 0.4].map(|volume| {
        let path = dir.join(format!("{volume}.mp4"));
        let mut make_it = command("ffmpeg");
        make_it.args(["-loglevel", "error", "-f", "lavfi", "-i", "color=red:s=320x200:r=60:d=2"]);
        make_it.args(["-f", "lavfi", "-i", &format!("sine=f=1000:d=2:r=48000,volume={volume}"), "-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"]).arg(&path);
        assert!(make_it.status().unwrap().success());
        path
    });
    let own = probe(&files[0]).unwrap();
    let mut edit = Edit::none(&own);
    assert!(edit.append((&files[0], &own), &files[1], &probe(&files[1]).unwrap()));
    edit.listen();
    let loud: Vec<f32> = edit.shots.iter().map(|s| s.loud.as_ref().unwrap()[0]).collect();
    assert!((loud[0] - loud[1] - 20.0).abs() < 1.0, "{loud:?}");
    assert_eq!(sound::listen(&files[1], &own, false).loud[..], loud[1..]);
    for (even, apart) in [(true, 0.0), (false, 20.0)] {
        edit.even = even;
        let to = dir.join("made.mp4");
        make(&files[0], &edit, &to);
        let mut copy = command("ffmpeg");
        copy.args(["-loglevel", "error", "-i"]).arg(&to).args(["-ac", "2", "-ar", "48000", "-f", "s16le", "-"]);
        let mut played = command("ffmpeg");
        played.args(edit.hearing(&Source::default(), &files[0], 0.0, 1));
        for heard in [samples(copy), samples(played)] {
            let by = strong(&heard, 1.0) - strong(&heard, 3.0);
            assert!((by - apart).abs() < 1.5, "{even}: {by}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Needs the session's sound server, and is all but silent there:
/// `cargo test xlip_is_heard -- --ignored`
#[test]
#[ignore]
fn xlip_is_heard_for_as_long_as_the_edit_lasts() {
    let dir = dir("heard");
    let path = clip(&dir, 3, true);
    let of = probe(&path).unwrap();
    let mut edit = Edit::none(&of);
    edit.voices[0].volume = 1;
    edit.cut(1.0, 2.0);
    let gains = Gains::default();
    gains.set(&edit.voices);
    let player = Player::new(&Arc::default(), 0, &path, &edit, &of, 0.5).unwrap();
    let start = Instant::now();
    let shown = std::thread::spawn(|| {
        std::thread::sleep(Duration::from_millis(700));
        Command::new("pw-cli").args(["ls", "Node"]).output().unwrap().stdout
    });
    player.play(&gains, |s| edit.place(0.5, s), || true);
    let took = start.elapsed().as_secs_f64();
    assert!(String::from_utf8(shown.join().unwrap()).unwrap().contains("\"xlip\""), "no such node");
    assert!((took - 1.5).abs() < 0.4, "{took}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn sides_of_a_cut_meet_in_every_way_and_the_ends_are_black() {
    let dir = dir("ways");
    let path = clip(&dir, 4, true);
    let of = probe(&path).unwrap();
    for (n, (way, _)) in join::WAYS.into_iter().enumerate() {
        let mut edit = Edit::none(&of);
        edit.cut(1.5, 2.5);
        (edit.cuts[0].way, edit.cuts[0].takes) = (way, 5);
        (edit.opens, edit.closes, edit.height) = (5, 5, Some(200));
        edit.pace(3.0, 3.5, 0.5);
        let to = dir.join(format!("{n}.mp4"));
        let made = make(&path, &edit, &to);
        // The part after the cut, half a second to the change of speed, gives
        // no more than its share.
        let wanted = 3.5 - if way == join::Way::Cut { 0.0 } else { join::fitting(0.5, 1.5, 0.5) };
        assert!((edit.length() - wanted).abs() < 0.05 && (made.length - wanted).abs() < 0.12, "{way:?}: {made:?}");
        assert_eq!(made.tracks.len(), 1);
        // Without what each pixel has for being there.
        let light = |t: f64| still(&to, t, (32, 20)).unwrap().iter().map(|&b| b as u32).sum::<u32>() - 32 * 20 * 255;
        assert!(light(0.0) == 0 && light(made.length - 0.06) * 5 < light(1.0), "{way:?}");
        // Played from just before the cut, it lasts as long as it should.
        let shown = played(edit.playing(&path, &of, 1.0, (64, 40), PLAY_RATE)).len() as f64 / (64.0 * 40.0 * 4.0) / PLAY_RATE as f64;
        let mut hear = command("ffmpeg");
        hear.args(edit.hearing(&of, &path, 1.0, 1));
        let heard = output(hear).unwrap().len() as f64 / (48_000.0 * 4.0);
        let left = 2.5 - if way == join::Way::Cut { 0.0 } else { join::fitting(0.5, 0.5, 0.5) };
        assert!((shown - left).abs() < 0.12 && (heard - left).abs() < 0.12, "{way:?}: {shown} {heard} {left}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// How much of a small picture's middle row is red, 0 to 1, where the rest is
/// blue.
fn red(picture: &[u8], (w, h): (usize, usize)) -> f64 {
    let row = &picture[w * 4 * (h / 2)..][..w * 4];
    row.as_chunks::<4>().0.iter().filter(|c| c[2] > c[0]).count() as f64 / w as f64
}

#[test]
fn a_copy_shows_what_is_in_the_frame_and_goes_closer_as_it_plays() {
    let dir = dir("frame");
    let path = dir.join("two 2026-12-24 09-05-07.mp4");
    let mut two = command("ffmpeg");
    two.args(["-loglevel", "error", "-f", "lavfi", "-i", "color=red:s=320x400:r=60:d=3", "-f", "lavfi", "-i", "color=blue:s=320x400:r=60:d=3"]);
    two.args(["-filter_complex", "hstack", "-c:v", "libx264", "-preset", "ultrafast", "-g", "30"]).arg(&path);
    assert!(two.status().unwrap().success());
    let of = probe(&path).unwrap();
    let mut edit = Edit::none(&of);
    (edit.frame.shape, edit.frame.x) = (3, 0.6);
    edit.zooms = vec![frame::Zoom { from: 1.0, to: 2.5, x: 0.0, y: 0.5, by: 2.0, ease: 4 }];
    // A cut and a speed of its own do not put it out of step.
    edit.cut(0.2, 0.7);
    edit.pace(1.5, 2.5, 0.5);
    let to = dir.join("a.mp4");
    let made = make(&path, &edit, &to);
    assert_eq!((made.w, made.h), (400, 400));
    let small = (40, 40);
    let played = played(edit.playing(&path, &of, 0.0, (40, 40), PLAY_RATE));
    for shown in [0.05, 0.4, 0.6, 0.7, 0.8, 1.5, 2.5, 2.7, 2.9, 3.2] {
        let at = edit.place(0.0, shown).unwrap();
        let area = edit.seen(&of, at);
        let wanted = ((320.0 - area.x) / area.w).clamp(0.0, 1.0);
        let copy = red(&still(&to, shown, (40, 40)).unwrap(), small);
        let play = red(&played[(shown * PLAY_RATE as f64) as usize * 40 * 40 * 4..][..40 * 40 * 4], small);
        let alone = output(one_picture(&path, at, &edit.show(&of, (at, at), (40, 40), "bilinear", "n")[1..])).unwrap();
        // (A picture early or late while it moves.)
        let near = |a: f64, by: f64| (a - wanted).abs() <= by;
        assert!(near(copy, 0.1) && near(play, 0.1) && near(red(&alone, small), 0.05), "{shown}: {wanted} {copy} {play}");
    }
    // All of it in a tall picture: something of it above, too.
    (edit.frame, edit.zooms) = (frame::Frame { shape: 2, whole: true, ..Default::default() }, Vec::new());
    let tall = make(&path, &edit, &dir.join("b.mp4"));
    assert_eq!((tall.w, tall.h), (226, 400));
    let picture = still(&dir.join("b.mp4"), 0.1, (28, 50)).unwrap();
    let light = |y: usize, x: usize| picture[(y * 28 + x) * 4..][..3].iter().map(|&b| b as u32).sum::<u32>();
    assert!((red(&picture, (28, 50)) - 0.5).abs() < 0.1 && light(4, 4) > 60 && light(4, 4) < light(25, 4));
    let _ = std::fs::remove_dir_all(dir);
}

/// Two seconds of one colour and one tone, `size` large.
fn plain(path: &Path, colour: &str, size: &str, rate: u32, hertz: u32) -> Source {
    let mut make_it = command("ffmpeg");
    make_it.args(["-loglevel", "error", "-f", "lavfi", "-i", &format!("color={colour}:s={size}:r={rate}:d=2")]);
    if hertz > 0 {
        make_it.args(["-f", "lavfi", "-i", &format!("sine=f={hertz}:d=2:r=44100")]);
    }
    make_it.args(["-c:v", "libx264", "-preset", "ultrafast", "-c:a", "aac"]).arg(path);
    assert!(make_it.status().unwrap().success());
    probe(path).unwrap()
}

#[test]
fn clips_of_any_size_and_rate_are_one_video_that_plays_as_it_is_made() {
    let dir = dir("shots");
    let files = ["red", "blue", "lime"].map(|c| dir.join(format!("{c}.mp4")));
    let own = plain(&files[0], "red", "320x200", 60, 400);
    let mut edit = Edit::none(&own);
    // One of another shape and rate, and one with no sound.
    assert!(edit.append((&files[0], &own), &files[1], &plain(&files[1], "blue", "200x200", 30, 1000)));
    assert!(edit.append((&files[0], &own), &files[2], &plain(&files[2], "lime", "320x200", 60, 0)));
    // The end of the first comes last, slowly; the others fade.
    assert!(edit.swap((&files[0], &own), (1.0, 2.0), true).is_some() && edit.swap((&files[0], &own), (3.0, 4.0), true).is_some());
    let of = edit.together(&own);
    edit.pace(5.0, 6.0, 0.5);
    let fades = edit.split_at(3.0).unwrap();
    (edit.cuts[fades].way, edit.cuts[fades].takes) = (join::Way::Fade, 5);
    let to = dir.join("all.mp4");
    let made = make(&files[0], &edit, &to);
    assert!((edit.length() - 6.5).abs() < 0.01 && (made.length - 6.5).abs() < 0.12 && (made.w, made.h) == (320, 200), "{made:?}");
    // What is in the middle of a picture, and at its side.
    let said = |px: &[u8]| {
        let name = |at: usize| match px[at * 4..][..3].iter().map(|&c| c > 100).collect::<Vec<_>>()[..] {
            [false, false, true] => 'r',
            [true, false, false] => 'b',
            [false, true, false] => 'g',
            [false, false, false] => '-',
            _ => '?',
        };
        [name(10 * 32 + 16), name(10 * 32 + 1)]
    };
    let played = played(edit.playing(&files[0], &of, 0.5, (32, 20), PLAY_RATE));
    for (shown, wanted) in [(0.6, ['r', 'r']), (0.9, ['r', 'r']), (1.1, ['b', '-']), (2.3, ['b', '-']), (3.1, ['g', 'g']), (4.4, ['g', 'g']), (4.6, ['r', 'r']), (6.4, ['r', 'r'])] {
        let copy = said(&still(&to, shown, (32, 20)).unwrap());
        let play = said(&played[((shown - 0.5) * PLAY_RATE as f64) as usize * 32 * 20 * 4..]);
        let (path, at, alike) = edit.seen_in(&files[0], &of, edit.place(0.0, shown).unwrap());
        let one = said(&output(one_picture(path, at, &format!("{alike}scale=32:20"))).unwrap());
        assert_eq!((copy, play, one), (wanted, wanted, wanted), "{shown}");
    }
    // Its sound is as long, with each where its pictures are.
    let mut hear = command("ffmpeg");
    hear.args(edit.hearing(&of, &files[0], 0.5, of.tracks.len()));
    let heard: Vec<i16> = output(hear).unwrap().as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect();
    assert!((heard.len() as f64 / 96_000.0 - 6.0).abs() < 0.12, "{}", heard.len());
    // How often it goes up through nothing in a tenth of a second.
    let hertz = |t: f64| heard[(t * 48_000.0) as usize * 2..][..9600].as_chunks::<2>().0.iter().map(|c| c[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() * 10;
    for (shown, wanted) in [(0.7, 400), (1.5, 1000), (3.5, 0), (5.0, 400)] {
        assert!(hertz(shown - 0.5).abs_diff(wanted) <= 20, "{shown}: {}", hertz(shown - 0.5));
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_is_written_is_in_the_copy_where_and_when_it_was_seen() {
    let dir = dir("written");
    let path = dir.join("a.mp4");
    let of = plain(&path, "blue", "640x400", 60, 0);
    let mut edit = Edit::none(&of);
    let text = title::Text { from: 0.5, to: 1.5, text: "Look".into(), x: 0.3, y: 0.7, size: 28, look: 3, colour: 1, fade: 4 };
    edit.texts = vec![text.clone(), title::Text { text: " ".into(), ..text.clone() }];
    // Cut in the middle of it, and slow after that.
    edit.cut(0.9, 1.1);
    edit.pace(1.1, 2.0, 0.5);
    let to = dir.join("b.mp4");
    make(&path, &edit, &to);
    let drawn = title::draw(&text.looks((640, 400))).unwrap();
    let blue = 0xFF00_00FFu32;
    for shown in [0.3, 0.6, 0.7, 0.8, 1.0, 1.2, 1.5, 1.8] {
        let at = edit.place(0.0, shown).unwrap();
        let mut wanted = vec![blue; 640 * 400];
        title::put(&mut wanted, (640, 400), &drawn, text.place(&drawn, (640, 400)), text.there(at));
        let made = pixels(&still(&to, shown, (640, 400)).unwrap());
        // A picture early or late, it is a little more or less there.
        let off = |a: &u32, b: &u32| a.to_be_bytes().iter().zip(b.to_be_bytes()).map(|(a, b)| a.abs_diff(b) as u32).sum::<u32>();
        let far = made.iter().zip(&wanted).filter(|(a, b)| off(a, b) > 130).count();
        assert!(far < 640 * 400 / 100, "{shown}: {far} of them, {}", text.there(at));
        // Blue has no green in it, and what is written has.
        let green = |all: &[u32]| all.iter().map(|p| *p >> 8 & 0xFF).sum::<u32>() as f64 / (640.0 * 400.0);
        assert!((green(&made) - green(&wanted)).abs() < 2.5, "{shown}: {} {}", green(&made), green(&wanted));
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// How often each of `heard`, two channels a sample, goes up through nothing
/// in the second it would at `t`.
fn hertz(heard: &[i16], channels: usize, first: usize, t: f64) -> usize {
    let one: Vec<i16> = heard[(t * 48_000.0) as usize * channels..].iter().skip(first).step_by(channels).take(4800).copied().collect();
    one.windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count() * 10
}

fn samples(ask: Command) -> Vec<i16> {
    output(ask).unwrap().as_chunks::<2>().0.iter().map(|&b| i16::from_le_bytes(b)).collect()
}

#[test]
fn a_song_is_heard_where_it_was_put_in_the_copy_and_while_it_plays() {
    let dir = dir("song");
    // 600 Hz in its first second, 1600 in the next, and so on.
    let song = dir.join("song.flac");
    let mut ask = command("ffmpeg");
    ask.args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", "aevalsrc='0.4*sin(2*PI*t*(600+1000*floor(t)))':d=6:s=44100"]).arg(&song);
    output(ask).unwrap();
    let length = song::length(&song).unwrap();
    assert!((length - 6.0).abs() < 0.05);
    for tracks in [0, 1] {
        let path = dir.join(format!("clip{tracks}.mp4"));
        let of = plain(&path, "blue", "320x200", 60, tracks * 300);
        for cut in [false, true] {
            let mut edit = Edit::none(&of);
            // Between 0.5 and 1 nothing is left: the clip's 1.5 is at 1.
            if cut {
                edit.cut(0.5, 1.0);
            }
            let begins = if cut { 1.0 } else { 1.5 };
            edit.add_song(&song, length, 1.5, &of);
            edit.skip_song(0, 1.0);
            (edit.songs[0].fade, edit.songs[0].volume) = (0, 200);
            edit.voices.iter_mut().for_each(|v| v.volume = 5);
            let to = dir.join(format!("copy{tracks}{cut}.mp4"));
            let made = make(&path, &edit, &to);
            assert!((made.length - edit.length()).abs() < 0.1 && made.tracks.len() == 1, "{made:?}");
            let mut ask = command("ffmpeg");
            ask.args(["-nostdin", "-loglevel", "error", "-i"]).arg(&to).args(["-f", "s16le", "-ar", "48000", "-ac", "2", "pipe:1"]);
            let copy = samples(ask);
            // From the beginning, and from the middle of the song on.
            let own = tracks as usize;
            for from in [0.0, begins + 0.3] {
                let mut ask = command("ffmpeg");
                ask.args(edit.hearing(&of, &path, edit.place(0.0, from).unwrap(), own));
                let play = samples(ask);
                let channels = 2 * (own + 1);
                assert!((play.len() as f64 / channels as f64 / 48_000.0 - (edit.length() - from)).abs() < 0.05);
                for (t, wanted) in [(0.2, 0), (begins + 0.4, 1600)] {
                    if t >= from {
                        assert!(hertz(&play, channels, channels - 1, t - from).abs_diff(wanted) <= 20, "{tracks} {cut} {from} {t}: {}", hertz(&play, channels, channels - 1, t - from));
                    }
                    let clip = if wanted == 0 { tracks as usize * 300 } else { wanted };
                    assert!(hertz(&copy, 2, 0, t).abs_diff(clip) <= 20, "{tracks} {cut} {t}: {}", hertz(&copy, 2, 0, t));
                }
                if tracks > 0 {
                    assert!(hertz(&play, channels, 0, 0.1).abs_diff(300) <= 10);
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_song_is_listened_to_for_its_beats_and_a_clip_is_not() {
    let dir = dir("beats");
    let song = dir.join("a song.flac");
    let mut make_it = command("ffmpeg");
    make_it.args(["-loglevel", "error", "-f", "lavfi", "-i", "aevalsrc='0.7*sin(120*PI*t)*exp(-20*mod(t,0.5))':s=44100:d=20"]).arg(&song);
    assert!(make_it.status().unwrap().success());
    let (of, _) = song::alone(&song).unwrap();
    let beats = sound::listen(&song, &of, true).beats;
    assert!(beats.len() == 40 && beats.iter().enumerate().all(|(k, b)| (b - k as f32 / 2.0).abs() < 0.02), "{beats:?}");
    assert!(sound::listen(&song, &of, false).beats.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn songs_that_overlap_are_as_loud_together_as_one() {
    let dir = dir("crossfade");
    let path = dir.join("clip.mp4");
    let of = plain(&path, "blue", "320x200", 60, 0);
    let mut edit = Edit::none(&of);
    for (hertz, from, to) in [(500, 0.0, of.length * 0.6), (2000, of.length * 0.4, of.length)] {
        let song = dir.join(format!("{hertz}.flac"));
        let mut ask = command("ffmpeg");
        ask.args(["-nostdin", "-loglevel", "error", "-f", "lavfi", "-i", &format!("aevalsrc='0.4*sin(2*PI*t*{hertz})':d=6:s=48000")]).arg(&song);
        output(ask).unwrap();
        edit.songs.push(song::Song { path: song, length: 6.0, from, to, skip: 0.0, volume: 100, fade: 0, beats: 2 });
    }
    let to = dir.join("copy.mp4");
    make(&path, &edit, &to);
    let mut ask = command("ffmpeg");
    ask.args(["-nostdin", "-loglevel", "error", "-i"]).arg(&to).args(["-f", "s16le", "-ar", "48000", "-ac", "2", "pipe:1"]);
    let copy = samples(ask);
    let mut ask = command("ffmpeg");
    ask.args(edit.hearing(&of, &path, 0.0, 0));
    let play = samples(ask);
    // How loud a twentieth of a second is, of what is heard together.
    let loud = |heard: &[i16], songs: usize, share: f64| {
        let frames = heard.as_chunks::<2>().0[(share * of.length * 48_000.0) as usize * songs..].chunks_exact(songs).take(2400);
        let sum: f64 = frames.map(|f| f.iter().map(|c| c[0] as f64).sum::<f64>().powi(2)).sum();
        (sum / 2400.0).sqrt()
    };
    let alone = loud(&copy, 1, 0.2);
    assert!(alone > 5000.0);
    for share in [0.42, 0.45, 0.5, 0.55, 0.58, 0.8] {
        for (heard, songs) in [(&copy, 1), (&play, 2)] {
            let there = loud(heard, songs, share);
            assert!((there / alone - 1.0).abs() < 0.1, "{share} {songs}: {there} {alone}");
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Clips whose every picture says by how light it is which one it is.
fn counted(dir: &Path, count: usize) -> Vec<PathBuf> {
    let clip = |k: usize| {
        let path = dir.join(format!("counted{k}.mp4"));
        let mut ask = command("ffmpeg");
        ask.args(["-loglevel", "error", "-f", "lavfi", "-i", "color=black:s=64x40:r=60:d=2,geq=lum='20+N':cb=128:cr=128,setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709", "-f", "lavfi", "-i", "sine=f=500:d=2"]);
        ask.args(["-c:v", "libx264", "-preset", "ultrafast", "-qp", "0", "-g", "30", "-pix_fmt", "yuv420p", "-c:a", "aac"]);
        assert!(ask.arg(&path).status().unwrap().success());
        path
    };
    (0..count).map(clip).collect()
}

#[test]
fn a_stretch_goes_on_with_the_very_picture_that_follows() {
    let dir = dir("stretches");
    let files = counted(&dir, 4);
    let own = probe(&files[0]).unwrap();
    let mut edit = Edit::none(&own);
    for file in &files[1..] {
        assert!(edit.append_edited((&files[0], &own), file, &own, None));
    }
    let of = edit.together(&own);
    let feeds = edit.feeds(&of, &files[0], &[]);
    assert_eq!(feeds.len(), 3);
    assert!(feeds.iter().all(|f| f.iter().filter(|a| *a == "-i").count() <= 2));
    let all: Vec<u8> = feeds.into_iter().flat_map(|f| played(vec![(f, None)])).collect();
    // How light the first pixel of each is, which is what says which it was.
    let light: Vec<f64> = all.chunks(64 * 40 * 3 / 2).map(|p| p[0] as f64 - 20.0).collect();
    assert!((light.len() as f64 - edit.length() * 60.0).abs() <= 1.0, "{} {}", light.len(), edit.length() * 60.0);
    let pieces = edit.joined();
    let mut alone = 0;
    for (n, light) in light.iter().enumerate() {
        let shown = (n as f64 + 0.5) / 60.0;
        let at = join::place(&pieces, shown).unwrap();
        let (file, soon) = ((at / 2.0).floor(), join::place(&pieces, shown + 0.02));
        // Where another is seen, too, it is a mix.
        if (file == 0.0 || at % 2.0 > 0.82) && soon.is_none_or(|s| (s / 2.0).floor() == file) {
            alone += 1;
            assert!((light - (at % 2.0 * 60.0).floor()).abs() <= 1.0, "{n}: {light} {at}");
        }
    }
    assert!(alone > 170, "{alone}");
    // Made of all, it is as long, with the colours written down as they were.
    let to = dir.join("copy.mp4");
    let made = make(&files[0], &edit, &to);
    assert!((made.length - edit.length()).abs() < 0.05, "{made:?}");
    assert!(colours(&to) == colours(&files[0]) && colours(&to).len() == 8, "{:?}", colours(&to));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_copy_of_many_files_that_fails_or_is_stopped_leaves_nothing() {
    let dir = dir("unfinished");
    let files = counted(&dir, 4);
    let own = probe(&files[0]).unwrap();
    let mut edit = Edit::none(&own);
    for file in &files[1..] {
        assert!(edit.append_edited((&files[0], &own), file, &own, None));
    }
    let of = edit.together(&own);
    let to = dir.join("copy.mp4");
    let stop = AtomicBool::new(false);
    let stopped = copy(&files[0], &edit, &of, &to, &stop, |_| stop.store(true, Ordering::Relaxed));
    assert_eq!(stopped, Err("stopped".into()));
    // The sound of one that is not there would be missed at once.
    edit.voices.iter_mut().for_each(|v| v.on = false);
    std::fs::remove_file(&files[3]).unwrap();
    let failed = copy(&files[0], &edit, &of, &to, &AtomicBool::new(false), |_| ());
    assert!(failed.as_ref().is_err_and(|why| why != "stopped"), "{failed:?}");
    assert!(!to.exists() && !to.with_extension("part").exists());
    let _ = std::fs::remove_dir_all(dir);
}

/// What the longest compilation costs: `XIQ_CLIP` as often as there can be
/// clips, each fading into the next, with `XIQ_SONG` under it twice.
#[test]
#[ignore]
fn a_compilation_is_measured() {
    let (Some(clip), Some(song)) = (std::env::var_os("XIQ_CLIP"), std::env::var_os("XIQ_SONG")) else { return };
    // What all programs of ours have in memory together, at the most.
    let (most, over) = (Arc::new(Mutex::new(0)), Arc::new(AtomicBool::new(false)));
    let watch = {
        let (most, over) = (most.clone(), over.clone());
        std::thread::spawn(move || {
            while !over.load(Ordering::Relaxed) {
                let ours = format!("/proc/{}/task", std::process::id());
                let threads = std::fs::read_dir(ours).unwrap().filter_map(|t| std::fs::read_to_string(t.ok()?.path().join("children")).ok());
                let pids: Vec<String> = threads.flat_map(|c| c.split_whitespace().map(String::from).collect::<Vec<_>>()).collect();
                let rss = |pid: &String| std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?.lines().find(|l| l.starts_with("RssAnon"))?.split_whitespace().nth(1)?.parse::<u64>().ok();
                let now = pids.iter().filter_map(rss).sum::<u64>() / 1024;
                let mut most = most.lock().unwrap();
                *most = now.max(*most);
                drop(most);
                std::thread::park_timeout(Duration::from_millis(20));
            }
        })
    };
    let taken = || std::mem::take(&mut *most.lock().unwrap());
    let dir = dir("compilation");
    let files: Vec<PathBuf> = (0..shots::MOST).map(|k| dir.join(format!("{k}.mp4"))).collect();
    files.iter().for_each(|f| std::os::unix::fs::symlink(&clip, f).unwrap());
    let own = probe(&files[0]).unwrap();
    let mut edit = Edit::none(&own);
    for file in &files[1..] {
        assert!(edit.append_edited((&files[0], &own), file, &own, None));
    }
    let of = edit.together(&own);
    let length = song::length(Path::new(&song)).unwrap();
    for from in [0.0, of.length * 0.5] {
        edit.add_song(Path::new(&song), length, from, &of);
    }
    let (stage, tell) = (Arc::new(Stage::default()), channel());
    let say = Tell { done: tell.0, wake: Arc::new(std::fs::OpenOptions::new().write(true).open("/dev/null").unwrap().into()) };
    let gains = Gains::default();
    for at in [0.0, own.length * 1.5 - 4.0] {
        let start = Instant::now();
        let what = Play { path: files[0].clone(), of: of.clone(), edit: edit.clone(), at, size: (1280, 800), quiet: true };
        let turn = stage.ask(Wanted::Clip(what));
        let (_, wanted) = stage.next().unwrap();
        let mut late = Vec::new();
        std::thread::scope(|threads| {
            threads.spawn(|| perform(&stage, turn, wanted, &gains, &say));
            for n in 0..PLAY_RATE * 8 {
                let Ok(Done::Frame { .. }) = tell.1.recv_timeout(Duration::from_secs(20)) else { panic!("no picture") };
                late.push((start.elapsed().as_secs_f64(), n));
            }
            stage.stop();
        });
        let first = late[0].0;
        let worst = late.iter().map(|(t, n)| t - first - *n as f64 / PLAY_RATE as f64).fold(0.0, f64::max);
        println!("played from {at:.0}: the first picture after {first:.2} s, none more than {:.0} ms late, {} MB", worst * 1e3, taken());
        while tell.1.try_recv().is_ok() {}
    }
    let mut hear = command("ffmpeg");
    hear.args(edit.hearing(&of, &files[0], 0.0, of.tracks.len()));
    let start = Instant::now();
    let heard = output(hear).unwrap().len() as f64 / 192_000.0 / (of.tracks.len() + edit.songs.len()) as f64;
    println!("{heard:.1} s of sound in {:.1} s, {} MB", start.elapsed().as_secs_f64(), taken());
    let start = Instant::now();
    let made = make(&files[0], &edit, &dir.join("made.mp4"));
    println!("{:.1} s of video made in {:.1} s, {} MB of file, {} MB of memory", made.length, start.elapsed().as_secs_f64(), made.bytes / 1_000_000, taken());
    over.store(true, Ordering::Relaxed);
    watch.join().unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_clip_of_one_key_picture_has_them_for_its_timeline_too() {
    let dir = dir("few");
    let path = dir.join("few.mp4");
    let mut make_it = command("ffmpeg");
    make_it.args(["-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=320x200:r=30:d=4", "-c:v", "libx264", "-preset", "ultrafast", "-g", "999"]).arg(&path);
    assert!(make_it.status().unwrap().success());
    let worker = Worker::spawn().unwrap();
    let turn = worker.film(Stills { path, apart: 1.0, first: 2, count: 2 });
    let (start, mut there, mut over) = (Instant::now(), Vec::new(), false);
    while !over && start.elapsed() < Duration::from_secs(5) {
        for done in worker.take() {
            match done {
                Done::Still { n, .. } => there.push(n),
                Done::Stills { turn: of } => over = of == turn,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(there, [2, 3]);
    let _ = std::fs::remove_dir_all(dir);
}

/// The ffmpegs that have something of `dir` open, by what they were told.
fn at_work(dir: &Path) -> usize {
    let dir = dir.to_str().unwrap();
    let told = |e: std::fs::DirEntry| std::fs::read(e.path().join("cmdline")).ok();
    let all = std::fs::read_dir("/proc").unwrap().flatten().filter_map(told);
    all.filter(|told| told.starts_with(b"ffmpeg") && String::from_utf8_lossy(told).contains(dir)).count()
}

/// A drag along the strip asks for a player at every step: what was asked for
/// before must not go on beside it. It once filled the memory with 270 of them.
#[test]
fn a_player_asked_for_over_and_over_is_one_player() {
    let dir = dir("over");
    let path = clip(&dir, 4, false);
    let of = probe(&path).unwrap();
    for only_one in [false, true] {
        let worker = Worker::spawn().unwrap();
        let (mut most, mut turn) = (0, 0);
        for n in 0..40 {
            let play = Play { path: path.clone(), edit: Edit::none(&of), of: of.clone(), at: n as f64 * 0.05, size: (64, 40), quiet: true };
            turn = worker.play(play, only_one);
            std::thread::sleep(Duration::from_millis(3));
            most = most.max(at_work(&dir));
        }
        assert!(most <= 1, "{most} at once");
        let start = Instant::now();
        let shown = |d: &Done| matches!(d, Done::Frame { turn: of, .. } if *of == turn);
        while !worker.take().iter().any(shown) {
            assert!(start.elapsed() < Duration::from_secs(2), "the last one asked for never came");
            std::thread::sleep(Duration::from_millis(2));
        }
        drop(worker);
        let start = Instant::now();
        while at_work(&dir) > 0 {
            assert!(start.elapsed() < Duration::from_secs(1), "one goes on with nobody there");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// Should memory run out all the same, these go first, not the user's browser.
#[test]
fn what_is_started_for_a_clip_is_the_first_to_go() {
    let mut ask = command("cat");
    ask.arg("/proc/self/oom_score_adj");
    assert_eq!(output(ask).unwrap(), b"1000\n");
}

/// Sound alone: a second at 330 hertz, a second of 2200, a second of 330.
fn three_tones(path: &Path) {
    let mut make = command("ffmpeg");
    make.args(["-loglevel", "error", "-f", "lavfi", "-i", "aevalsrc='0.3*sin(2*PI*if(between(t,1,2),2200,330)*t)':s=48000:d=3"]);
    make.args(["-ac", "2", "-c:a", "pcm_s16le"]).arg(path);
    assert!(make.status().unwrap().success());
}

#[test]
fn sound_alone_is_listed_looked_at_and_copied_as_it_was_edited() {
    let dir = dir("alone");
    let path = dir.join("Sound 2026-12-24 08-00-00.wav");
    three_tones(&path);
    std::fs::write(dir.join("notes.txt"), b"no sound").unwrap();
    // (One that was cut short by its recorder's end is a file like any other.)
    std::fs::write(dir.join("Sound 2026-12-23 08-00-00.recording"), b"so far").unwrap();
    assert_eq!(list_sounds(&dir, &Default::default()).len(), 2);
    std::fs::remove_file(dir.join("Sound 2026-12-23 08-00-00.m4a")).unwrap();
    let listed = list_sounds(&dir, &Default::default());
    assert!(listed.len() == 1 && listed[0].sound && listed[0].path == path && list(&dir, &Default::default()).is_empty());
    assert_eq!(probe(&dir.join("notes.txt")), None);
    let of = probe(&path).unwrap();
    assert!(of.is_sound() && of.plain && of.tracks == ["Sound"] && (of.length - 3.0).abs() < 0.01, "{of:?}");
    let found = wave(&path).unwrap();
    assert_eq!(unpack(&pack(&of, &found)), Some((of.clone(), &found[..])));
    let Look::Wave(bars) = seen(&of, &found) else { panic!("a wave") };
    assert!(bars.len() == WAVE && bars.iter().all(|b| *b > 0.5), "{bars:?}");

    // What is high is cut out of it, and it goes on twice as fast.
    let mut edit = Edit::none(&of);
    assert!(!edit.is_the_file(&of) && edit.cut(1.0, 2.0));
    edit.speed = 2.0;
    let to = dir.join("Shared/cut.mp3");
    let made = make(&path, &edit, &to);
    assert!(made.is_sound() && !made.plain && (made.length - 1.0).abs() < 0.1, "{made:?}");
    assert!((made.bytes as f64 / edit.bytes(&of) as f64 - 1.0).abs() < 0.15, "{} of {}", made.bytes, edit.bytes(&of));
    assert!(loud(&to, 330) > -25.0 && loud(&to, 2200) < -45.0, "{} {}", loud(&to, 330), loud(&to, 2200));
    // That can be pasted as it is.
    assert!(Edit::none(&made).is_the_file(&made));

    // With another after it, as clips are joined.
    let mut edit = Edit::none(&of);
    assert!(edit.append((&path, &of), &to, &made));
    let joined = make(&path, &edit, &dir.join("joined.mp3"));
    assert!((joined.length - 4.0).abs() < 0.15, "{joined:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_song_with_a_picture_on_its_cover_is_sound_alone() {
    let v = |kind: &str| format!(r#"{{"streams":[{{"codec_type":"audio","codec_name":"mp3","disposition":{{"default":1,"attached_pic":0}}}},{{"codec_type":"video","width":600,"height":600,"avg_frame_rate":"0/0","disposition":{{"default":0,"attached_pic":{kind}}}}}],"format":{{"duration":"3.5","size":"9"}}}}"#);
    assert!(probed(&v("1")).unwrap().is_sound());
    assert_eq!(probed(&v("0")).unwrap().w, 600);
    assert_eq!(probed(r#"{"streams":[{"codec_type":"subtitle"}],"format":{"duration":"3.5","size":"9"}}"#), None);
}

/// Nothing is seen, but where it is, it is told, over a cut, in time.
#[test]
fn sound_alone_plays_on_over_a_cut() {
    let dir = dir("along");
    let path = dir.join("a.wav");
    three_tones(&path);
    let of = probe(&path).unwrap();
    let worker = Worker::spawn().unwrap();
    let mut edit = Edit::none(&of);
    edit.cut(0.2, 2.8);
    let start = Instant::now();
    let turn = worker.play(Play { path, of, edit, at: 0.0, size: (0, 0), quiet: true }, false);
    let mut places = Vec::new();
    'all: while start.elapsed() < Duration::from_secs(5) {
        for done in worker.take() {
            match done {
                Done::Frame { turn: of, at, px } => {
                    assert!(of == turn && px.is_empty());
                    places.push(at);
                }
                Done::Played { .. } => break 'all,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let took = start.elapsed().as_secs_f64();
    assert!((12..=13).contains(&places.len()) && places[0] == 0.0 && (0.36..1.5).contains(&took), "{took} {places:?}");
    assert!(places.windows(2).all(|w| w[0] < w[1]) && places.iter().all(|p| *p < 0.2 || *p >= 2.8));
    let _ = std::fs::remove_dir_all(dir);
}

/// As xic records it: two programs, after both of them together.
fn two_programs(path: &Path) {
    let mut make = command("ffmpeg");
    make.args(["-loglevel", "error"]);
    for hertz in [330, 2200] {
        make.args(["-f", "lavfi", "-i", &format!("aevalsrc='0.3*sin(2*PI*{hertz}*t)':s=48000:d=2")]);
    }
    make.args(["-filter_complex", "[0:a][1:a]amix=inputs=2:normalize=0[m]", "-map", "[m]", "-map", "0:a", "-map", "1:a"]);
    for (k, name) in [ALL, "Spotify", "Discord"].into_iter().enumerate() {
        make.args([format!("-metadata:s:a:{k}"), format!("handler_name={name}"), format!("-disposition:a:{k}"), if k == 0 { "default" } else { "0" }.into()]);
    }
    make.args(["-ac", "2", "-c:a", "pcm_s16le", "-f", "mp4"]).arg(path);
    assert!(make.status().unwrap().success());
}

#[test]
fn a_recording_of_sound_has_each_program_to_itself_and_all_of_them_for_others() {
    let dir = dir("programs");
    let path = dir.join("Sound 2026-12-25 08-00-00.m4a");
    two_programs(&path);
    let of = probe(&path).unwrap();
    assert!(of.is_sound() && of.mixed && of.all && of.tracks == ["Spotify", "Discord"], "{of:?}");
    let heard = |edit: &Edit, name: &str| {
        let to = dir.join(name);
        make(&path, edit, &to);
        [330, 2200].map(|hertz| loud(&to, hertz))
    };
    // All of it is heard once, not once more in what they are together.
    let both = heard(&Edit::none(&of), "both.mp3");
    let whole = [330, 2200].map(|hertz| loud(&path, hertz));
    assert!((0..2).all(|k| (both[k] - whole[k]).abs() < 1.0), "{both:?} {whole:?}");
    for off in 0..2 {
        let mut edit = Edit::none(&of);
        edit.voices[off].on = false;
        let [low, high] = heard(&edit, "one.mp3");
        assert!((low - high) * [-1.0, 1.0][off] > 30.0, "{off}: {low} {high}");
    }

    // Each is listened to for its own wave and loudness, and played by itself.
    let sound = sound::listen(&path, &of, false);
    assert!(sound.waves.len() == 2 && sound.loud.len() == 2 && level::measure(&path, &of).len() == 2);
    let own: Vec<i16> = {
        let mut read = command("ffmpeg");
        read.args(Edit::none(&of).hearing(&of, &path, 0.0, 2));
        output(read).unwrap().as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
    };
    let rises = |side: usize| own.chunks(4).map(|f| f[side]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0 && w[1] >= 0).count();
    assert!((640..680).contains(&rises(0)) && (4380..4420).contains(&rises(2)), "{} {}", rises(0), rises(2));

    // Twice one after the other, without one of them.
    let mut edit = Edit::none(&of);
    assert!(edit.append((&path, &of), &path, &of) && !edit.together(&of).mixed);
    edit.voices[1].on = false;
    let [low, high] = heard(&edit, "joined.mp3");
    assert!(low - high > 30.0, "{low} {high}");

    // What only plays the first track, as the soundboard, hears all.
    assert!(whole.iter().all(|l| *l > -25.0), "{whole:?}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn only_what_xic_recorded_has_a_first_track_that_is_not_a_program_s() {
    let v = |name: &str, others: u8, video: &str| {
        let track = |name: &str, on: u8| format!(r#"{{"codec_type":"audio","codec_name":"pcm_s16le","tags":{{"handler_name":"{name}"}},"disposition":{{"default":{on}}}}}"#);
        probed(&format!(r#"{{"streams":[{video}{},{}],"format":{{"duration":"3.5","size":"9"}}}}"#, track(name, 1), track("Spotify", others))).unwrap()
    };
    let of = v(ALL, 0, "");
    assert!(of.mixed && of.all && of.tracks == ["Spotify"]);
    let video = r#"{"codec_type":"video","width":64,"height":48,"avg_frame_rate":"60/1"},"#;
    for of in [v("Discord", 0, ""), v(ALL, 1, ""), v(ALL, 0, video)] {
        assert!(!of.mixed && of.tracks.len() == 2 && of.stream(1) == 1, "{of:?}");
    }
}
