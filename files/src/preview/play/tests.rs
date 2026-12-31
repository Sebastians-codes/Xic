use std::fs;
use std::path::Path;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use qxtui::render::CellBuffer;
use qxtui::terminal::pictures::{Format as Pixels, Pictures};
use qxtui::{Color, Rect, Size};

use super::*;

fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders").join(name);
    _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

/// A sound of so many seconds that says where in it one is: its samples count up by one every
/// 10 ms.
fn stairs(folder: &Path, seconds: usize) -> Source {
    let path = folder.join("stairs.wav");
    let samples = seconds * RATE;
    let mut wav = Vec::from(*b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0");
    wav[4..8].copy_from_slice(&(samples as u32 * 4 + 36).to_le_bytes());
    wav.extend((RATE as u32).to_le_bytes());
    wav.extend((RATE as u32 * 4).to_le_bytes());
    wav.extend(b"\x04\0\x10\0data");
    wav.extend((samples as u32 * 4).to_le_bytes());
    for sample in 0..samples {
        let step = (sample / (RATE / 100)) as i16 + 1;
        wav.extend(step.to_le_bytes());
        wav.extend(step.to_le_bytes());
    }
    fs::write(&path, wav).unwrap();
    Source { path, format: Format::Wav }
}

/// A player that writes to a file of its own each time it is started.
fn tape(folder: &Path) -> Player {
    let script = format!("exec cat > \"$(mktemp '{}/tape-XXXXXX')\"", folder.display());
    let arguments = Vec::leak(vec!["-c", &*String::leak(script)]);
    Player { program: "sh", arguments }
}

/// The steps heard, in the order they were played, silence left out, and with it the first
/// piece, which grows out of it.
fn heard(folder: &Path) -> Vec<Vec<i16>> {
    let files = fs::read_dir(folder).unwrap().map(|file| file.unwrap());
    let tapes = files.filter(|file| file.file_name().to_string_lossy().starts_with("tape-"));
    let mut tapes: Vec<_> =
        tapes.map(|tape| (tape.metadata().unwrap().modified().unwrap(), tape.path())).collect();
    tapes.sort();
    let steps = |path: &PathBuf| {
        let bytes = fs::read(path).unwrap();
        let sounds = |piece: &&[u8]| piece.iter().any(|&byte| byte != 0);
        let pieces = bytes.chunks(PIECE).skip_while(|piece| !sounds(piece)).skip(1);
        let frames = pieces.flat_map(|piece| piece.as_chunks::<4>().0);
        let mut steps: Vec<i16> = frames.map(|f| i16::from_le_bytes([f[0], f[1]])).collect();
        steps.retain(|&step| step != 0);
        steps.dedup();
        steps
    };
    tapes.iter().map(|(_, path)| steps(path)).collect()
}

/// Stops it also when a test fails: its threads would be waited for without end.
struct Stop<'a>(&'a Run);

impl Drop for Stop<'_> {
    fn drop(&mut self) {
        self.0.stop();
    }
}

/// Plays `source` while `meanwhile` steers it, then stops it.
fn while_playing(run: &Run, source: &Source, player: Player, meanwhile: impl FnOnce()) -> u32 {
    let changes = AtomicU32::new(0);
    let notice = |note| _ = changes.fetch_add(u32::from(note == Note::Changed), Ordering::SeqCst);
    thread::scope(|scope| {
        let play = scope.spawn(|| run.play(source, None, &[player], &notice));
        let stop = Stop(run);
        meanwhile();
        drop(stop);
        play.join().unwrap().unwrap();
    });
    changes.into_inner()
}

fn wait_for(what: &str, is_so: impl Fn() -> bool) {
    let begun = Instant::now();
    while !is_so() {
        assert!(begun.elapsed() < Duration::from_secs(20), "{what} never came");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_sound_is_played_whole_and_can_be_played_again() {
    let folder = folder("play-whole");
    let source = stairs(&folder, 1);
    let run = Run::new(None, true, 0.0, false);
    let changes = while_playing(&run, &source, tape(&folder), || {
        wait_for("the end", || run.standing().over);
        assert!((run.standing().at - 1.0).abs() < 0.3, "{:?}", run.standing());
        run.toggle();
        assert!(!run.standing().over);
        wait_for("the second end", || run.standing().over);
    });
    let whole: Vec<i16> = (3..=100).collect();
    assert_eq!((heard(&folder), changes), (vec![whole.clone(), whole], 2));
}

#[test]
fn a_seek_goes_on_from_there_and_a_pause_is_silent() {
    let folder = folder("play-seek");
    let source = stairs(&folder, 60);
    let run = Run::new(None, true, 0.0, false);
    while_playing(&run, &source, tape(&folder), || {
        wait_for("the beginning", || run.standing().at > 0.2);
        run.pause(true);
        let at = run.standing().at;
        thread::sleep(Duration::from_millis(150));
        let before: usize = heard(&folder).iter().map(Vec::len).sum();
        thread::sleep(Duration::from_millis(150));
        assert_eq!(heard(&folder).iter().map(Vec::len).sum::<usize>(), before);
        assert_eq!(run.standing().at, at);
        // sent on while paused it waits there
        run.seek(30.0);
        assert_eq!((run.standing().at, run.standing().paused), (30.0, true));
        run.pause(false);
        wait_for("the rest", || run.standing().at > 30.2);
    });
    let heard = heard(&folder);
    let last = heard.last().unwrap();
    assert!(last.iter().any(|&step| (3002..3040).contains(&step)), "{heard:?}");
    // nothing between the two places, and no more ahead than the clock was
    let ahead = |step: &&i16| (100..2900).contains(*step) || **step > 3100;
    assert_eq!(heard.iter().flatten().find(ahead), None);
}

#[test]
fn a_volume_makes_it_softer_and_mute_silent() {
    let folder = folder("play-volume");
    let source = stairs(&folder, 60);
    let run = Run::new(None, true, 50.0, false);
    run.set_volume(50, false);
    while_playing(&run, &source, tape(&folder), || {
        wait_for("the beginning", || run.standing().at > 50.2);
        run.set_volume(50, true);
        thread::sleep(Duration::from_millis(100));
        run.seek(20.0);
        wait_for("the rest", || run.standing().at > 20.2);
    });
    let all: Vec<i16> = heard(&folder).into_iter().flatten().collect();
    // half as loud to the ear is a quarter of the numbers
    assert!(all.iter().any(|step| (1250..1260).contains(step)), "{all:?}");
    assert!(all.iter().all(|step| *step < 1300), "{all:?}");
}

#[test]
fn without_a_player_it_says_so_and_goes_on_silently() {
    let folder = folder("play-none");
    let source = stairs(&folder, 1);
    let run = Run::new(None, true, 0.0, false);
    let player = Player { program: "no-such-player", arguments: &[] };
    while_playing(&run, &source, player, || {
        wait_for("the reason", || run.standing().silent.is_some());
    });
    let why = run.standing().silent.unwrap().to_string();
    assert!(why.contains("no-such-player"), "{why}");
}

/// Ten seconds of video that get a little brighter with each of their frames, 25 a second.
fn dawn(folder: &Path, sound: bool) -> Source {
    let path = folder.join("dawn.mkv");
    let mut command = Command::new("ffmpeg");
    command.args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i"]);
    command.arg("color=black:s=64x48:r=25:d=10,format=gray,geq=lum=N");
    if sound {
        command.args(["-f", "lavfi", "-i", "anullsrc=r=48000:cl=stereo", "-t", "10"]);
    }
    command.args(["-c:v", "ffv1", "-g", "1", "-c:a", "pcm_s16le"]).arg(&path);
    assert!(command.status().unwrap().success());
    Source { path, format: Format::Matroska }
}

/// Plays a video on a screen of its own. `meanwhile` is given what tells the frame on it.
fn watch(run: &Run, source: &Source, folder: &Path, meanwhile: impl FnOnce(&dyn Fn() -> f64)) {
    let pictures = Pictures::default();
    pictures.give_up_waiting();
    let (id, frames) = pictures.video(Size::new(32, 24), Pixels::Rgba);
    let screen = Screen { frames, rate: 25.0 };
    let tape = tape(folder);
    let shown = || {
        let (mut buffer, all) = (CellBuffer::new(4, 2), Rect::new(0, 0, 4, 2));
        pictures.paint(&mut buffer, all, id, all, Color::rgb(0, 0, 0));
        f64::from(buffer.get(1, 1).unwrap().bg.g())
    };
    thread::scope(|scope| {
        let play = scope.spawn(|| run.play(source, Some(screen), &[tape], &|_| ()));
        let stop = Stop(run);
        meanwhile(&shown);
        drop(stop);
        play.join().unwrap().unwrap();
    });
}

const FIT: Fit = Fit {
    cells: Size { w: 4, h: 2 },
    pixels: Size { w: 32, h: 24 },
    image: Size { w: 32, h: 24 },
    at: qxtui::Point { x: 0, y: 0 },
};

/// Whether the frames on the screen are the clock's, but for a busy moment.
fn keeps_time(run: &Run, shown: &dyn Fn() -> f64) -> bool {
    let in_time = (0..12).filter(|_| {
        thread::sleep(Duration::from_millis(20));
        (shown() - run.standing().at * 25.0).abs() < 4.0
    });
    in_time.count() >= 9
}

#[test]
fn a_video_keeps_time_with_its_sound_and_goes_where_it_is_sent() {
    let folder = folder("play-video");
    let source = dawn(&folder, true);
    let run = Run::new(Some(FIT), true, 4.0, false);
    watch(&run, &source, &folder, |shown| {
        wait_for("the start", || run.standing().at > 4.3);
        wait_for("the frame", || keeps_time(&run, shown));
        // and that without having to start anew
        assert_eq!(run.state().parts[VIDEO].leg, 0);
        run.pause(true);
        run.seek(6.0);
        wait_for("the frame at 6 s", || (shown() - 150.0).abs() < 1.5);
        assert_eq!(run.standing().at, 6.0);
        run.pause(false);
        wait_for("more", || run.standing().at > 6.3);
        wait_for("the frame", || keeps_time(&run, shown));
        // the end stays on the screen, and it can be sent back
        run.seek(9.8);
        wait_for("the end", || run.standing().over);
        assert!((shown() - 249.0).abs() < 1.5, "{}", shown());
        run.seek(2.0);
        wait_for("the frame at 2 s", || keeps_time(&run, shown) && run.standing().at > 2.0);
    });
}

#[test]
fn a_new_room_keeps_the_place() {
    let folder = folder("play-refit");
    let source = dawn(&folder, false);
    let run = Run::new(Some(FIT), false, 4.0, true);
    watch(&run, &source, &folder, |shown| {
        wait_for("the frame at 4 s", || (shown() - 100.0).abs() < 1.5);
        // a speck in the middle leaves the cell looked at black
        run.refit(Fit { image: Size::new(2, 2), ..FIT });
        wait_for("the speck", || shown() == 0.0);
        run.refit(FIT);
        wait_for("the same frame", || (shown() - 100.0).abs() < 1.5);
        assert_eq!((run.standing().at, run.standing().paused), (4.0, true));
    });
}

#[test]
fn a_new_room_at_the_end_is_for_playing_it_again() {
    let folder = folder("play-refit-over");
    let source = dawn(&folder, false);
    let run = Run::new(Some(FIT), false, 9.5, false);
    watch(&run, &source, &folder, |shown| {
        wait_for("the end", || run.standing().over);
        run.refit(Fit { image: Size::new(2, 2), ..FIT });
        // nothing is started for a picture that stands still
        assert!(run.standing().over && run.state().parts[VIDEO].decoder.is_none());
        run.seek(4.0);
        wait_for("the speck", || shown() == 0.0);
    });
}

#[test]
fn what_is_no_video_is_said_to_be_none() {
    let folder = folder("play-broken");
    let path = folder.join("broken.mkv");
    fs::write(&path, b"\x1a\x45\xdf\xa3 and nothing more").unwrap();
    let pictures = Pictures::default();
    let (_, frames) = pictures.video(Size::new(32, 24), Pixels::Rgba);
    let run = Run::new(Some(FIT), false, 0.0, false);
    let source = Source { path, format: Format::Matroska };
    let said = run.play(&source, Some(Screen { frames, rate: 25.0 }), &[], &|_| ());
    assert_eq!(said, Err(Failed::Because(UNREADABLE.into())));
}

#[test]
fn what_is_laid_over_a_video_shows_while_it_stands_still_too() {
    let folder = folder("play-laid");
    let source = dawn(&folder, false);
    let run = Run::new(Some(FIT), false, 0.0, false);
    watch(&run, &source, &folder, |shown| {
        wait_for("it plays", || shown() > 10.0);
        run.pause(true);
        thread::sleep(Duration::from_millis(100));
        let still = shown();
        let bar = Some(([-40.0, -40.0, 72.0, 64.0], 1.0));
        let body = Color::rgb(0, 251, 0);
        run.lay(Laid { of: FIT.pixels, bar, body, ..Laid::default() });
        wait_for("the bar", || shown() == 251.0);
        run.lay(Laid { of: FIT.pixels, ..Laid::default() });
        wait_for("the picture again", || shown() == still);
        assert!(run.standing().paused);
    });
}

#[test]
fn a_frame_of_the_size_before_is_not_put_while_those_of_a_new_one_are_to_come() {
    let pictures = Pictures::default();
    pictures.give_up_waiting();
    let old = Size::new(2, 2);
    let (_, mut frames) = pictures.video(old, Pixels::Rgba);
    let run = Run::new(None, false, 0.0, true);
    let mut plate = Plate { asked: old, ..Plate::default() };
    plate.take(&mut vec![255; 16], old);
    assert!(plate.put(&run, &mut frames));

    let laid = |bar| Laid { of: old, bar: Some(([0.0, 0.0, 2.0, 2.0], bar)), ..Laid::default() };
    run.lay(laid(0.5));
    plate.rest(&run, &mut frames);
    assert!(plate.laid == laid(0.5));

    plate.asked = Size::new(64, 48);
    frames.resize(plate.asked);
    run.lay(laid(1.0));
    plate.rest(&run, &mut frames);
    assert!(plate.laid == laid(0.5), "it has too few pixels for that");
}
