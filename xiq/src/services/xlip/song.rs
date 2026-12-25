//! Music under a clip: files of the user's own, which go on at their own speed
//! over whatever is cut, slowed or joined. Where one begins and ends is in the
//! clip's time; what is heard of it is worked out in that of what is made. Where
//! two overlap, the one that ends gives way to the one that begins.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::edit::{Edit, Source};
use super::join::{self, Piece};
use super::sound::MOST as TRACKS;
use super::voice::Voice;

/// That many are plenty, and each is one more file that is read.
pub const MOST: usize = 6;
/// How long it can take to come and to go, in tenths of a second.
pub const FADES: [u32; 7] = [0, 2, 5, 10, 20, 30, 50];
/// None of a song's beats, every second, each, or one more between any two:
/// what goes very fast is often counted at half of that, and the other way
/// round.
pub const BEATS: [&str; 4] = ["Off", "\u{bd}\u{d7}", "1\u{d7}", "2\u{d7}"];
/// No shorter, in seconds.
const LEAST: f64 = 0.2;
/// How long one gives way to the next that is put there, in seconds.
const CROSS: f64 = 2.0;
/// One comes after another only if it is heard so long after that.
const ALONE: f64 = 0.5;
/// What a song's file ends with.
pub const KINDS: [&str; 9] = ["mp3", "flac", "ogg", "opus", "oga", "m4a", "aac", "wav", "wma"];
/// As deep in a folder, and among as many files, is looked for them.
const DEEP: usize = 5;
const FILES: usize = 20_000;

#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub path: PathBuf,
    /// How long the file is.
    pub length: f64,
    /// Where in the clip it is heard.
    pub from: f64,
    pub to: f64,
    /// So much of its beginning is left out.
    pub skip: f64,
    /// In percent.
    pub volume: u32,
    /// In tenths of a second, at either end.
    pub fade: u32,
    /// Which of its beats cuts keep to, one of `BEATS`.
    pub beats: u8,
}

/// Where the moments of a clip are in what is made of it.
pub struct Course(Vec<Piece>);

impl Course {
    /// When the clip's `t` comes; of what is left out, when what is next does.
    pub fn shown(&self, t: f64) -> f64 {
        join::shown(&self.0, t)
    }

    pub fn place(&self, shown: f64) -> Option<f64> {
        join::place(&self.0, shown)
    }
}

/// How long a song takes to come, and to go, in seconds of what is made.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slopes {
    comes: f64,
    goes: f64,
    lasts: f64,
}

impl Slopes {
    /// How loud it is `t` seconds after its beginning, 0 to 1. Two that give
    /// way to each other are as loud together as one.
    pub fn there(&self, t: f64) -> f64 {
        let up = |far: f64, takes: f64| if takes > 0.0 { ((far / takes).clamp(0.0, 1.0) * std::f64::consts::FRAC_PI_2).sin() } else { 1.0 };
        up(t, self.comes) * up(self.lasts - t, self.goes)
    }

    /// The same for ffmpeg, in the song's time from its beginning.
    fn filter(&self) -> String {
        let mut filter = String::new();
        if self.comes > 0.0 {
            filter += &format!(",afade=t=in:st=0:d={:.3}:curve=qsin", self.comes);
        }
        if self.goes > 0.0 {
            filter += &format!(",afade=t=out:st={:.3}:d={:.3}:curve=qsin", self.lasts - self.goes, self.goes);
        }
        filter
    }
}

/// What is heard of a song by one who begins to listen some way in.
struct Heard {
    /// Before it begins,
    after: f64,
    /// how much of it is over by then,
    into: f64,
    /// how long it is still heard.
    lasts: f64,
}

impl Song {
    /// Its file's name, without what kind it is.
    pub fn name(&self) -> String {
        self.path.file_stem().map(|s| s.to_string_lossy().into()).unwrap_or_default()
    }

    /// Where in the clip it is over, begun at `from`; `None`: not before that
    /// is.
    fn over(&self, course: &Course, from: f64) -> Option<f64> {
        course.place(course.shown(from) + self.length - self.skip)
    }

    fn heard(&self, course: &Course, now: f64) -> Heard {
        let (start, end) = self.span(course);
        let first = start.max(now);
        Heard { after: first - now, into: first - start, lasts: (end - first).max(0.0) }
    }

    /// From when to when it is heard in what is made.
    fn span(&self, course: &Course) -> (f64, f64) {
        let start = course.shown(self.from);
        (start, course.shown(self.to).min(start + self.length - self.skip))
    }

    /// What ffmpeg is told to read for whoever listens from `now` on.
    fn input(&self, course: &Course, now: f64) -> Vec<String> {
        let heard = self.heard(course, now);
        if heard.lasts < 0.01 {
            // It has a place among them all the same.
            return ["-f", "lavfi", "-t", "0.1", "-i", "anullsrc=r=48000:cl=stereo"].map(String::from).into();
        }
        let (skip, lasts) = (format!("{:.4}", self.skip + heard.into), format!("{:.4}", heard.lasts));
        ["-ss", &skip, "-t", &lasts, "-i", &self.path.to_string_lossy()].map(String::from).into()
    }

    /// What is done to the input `k`, which that is: `[name]` at its time.
    fn filter(&self, slopes: Slopes, course: &Course, now: f64, k: usize, name: &str) -> String {
        let Heard { after, into, lasts } = self.heard(course, now);
        // Its fades are where they are, wherever one begins to listen.
        let fades = if lasts > 0.0 { slopes.filter() } else { String::new() };
        let begins = (after * 48_000.0).round() as u64;
        format!("[{k}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,asetpts=PTS-STARTPTS+{into:.4}/TB{fades},asetpts=PTS-STARTPTS,adelay={begins}S:all=1[{name}]")
    }
}

impl Edit {
    pub fn course(&self) -> Course {
        Course(self.joined())
    }

    /// How the song `k` comes and goes: as it is told to, but where it and
    /// another overlap, over just as long as they do.
    pub fn slopes(&self, course: &Course, k: usize) -> Slopes {
        let (start, end) = self.songs[k].span(course);
        let own = (self.songs[k].fade as f64 / 10.0).min((end - start) / 2.0);
        let (mut comes, mut goes) = (None, None);
        for (n, other) in self.songs.iter().enumerate() {
            let (a, b) = other.span(course);
            if n == k {
                continue;
            }
            if a < start && start < b && b < end {
                comes = Some((b - start).max(comes.unwrap_or(0.0)));
            }
            if start < a && a < end && end < b {
                goes = Some((end - a).max(goes.unwrap_or(0.0)));
            }
        }
        Slopes { comes: comes.unwrap_or(own), goes: goes.unwrap_or(own), lasts: end - start }
    }

    /// Where in the clip those beats of the song `k` are heard that are to be
    /// kept to, of those `found` in its file.
    pub fn beats(&self, course: &Course, k: usize, found: &[f32]) -> Vec<f64> {
        let (song, (start, end)) = (&self.songs[k], self.songs[k].span(course));
        let between = |n: usize| Some((found[n] + found.get(n + 1)?) / 2.0);
        let all: Vec<f32> = match song.beats {
            0 => Vec::new(),
            1 => found.iter().copied().step_by(2).collect(),
            2 => found.to_vec(),
            _ => (0..found.len()).flat_map(|n| std::iter::once(found[n]).chain(between(n))).collect(),
        };
        let heard = all.into_iter().map(|b| start + b as f64 - song.skip).filter(|t| (start..end).contains(t));
        heard.filter_map(|t| course.place(t)).collect()
    }

    /// Puts the song at `path` where the clip is at `from`, for as long as it
    /// is and there is room; another that is heard there gives way to it, and
    /// it to one that comes. Where that one has only just begun, it comes
    /// after it, or in the middle of it if that goes on to the end. Returns
    /// which it is.
    pub fn add_song(&mut self, path: &Path, length: f64, from: f64, of: &Source) -> Option<usize> {
        if self.songs.len() >= MOST || length < LEAST || of.length - from < LEAST {
            return None;
        }
        let (course, mut from) = (self.course(), from);
        // The one that is heard there the longest; after that, the next.
        while let Some(there) = self.songs.iter_mut().filter(|s| (s.from..s.to).contains(&from)).max_by(|a, b| a.to.total_cmp(&b.to)) {
            let ((start, end), here) = (there.span(&course), course.shown(from));
            if here - start > CROSS {
                if end - here > CROSS {
                    there.to = course.place(here + CROSS).unwrap_or(there.to);
                }
                break;
            }
            let after = course.place(end - CROSS.min((end - start) / 2.0));
            match after.filter(|a| *a > from && of.length - there.to > ALONE) {
                Some(after) => from = after,
                // It goes on to the end: they share what is left.
                None => {
                    let (middle, half) = ((here + end) / 2.0, CROSS.min((end - here) / 4.0) / 2.0);
                    if middle - half - here > LEAST {
                        there.to = course.place(middle + half).unwrap_or(there.to);
                        from = course.place(middle - half).unwrap_or(from);
                    }
                    break;
                }
            }
        }
        let mut song = Song { path: path.into(), length, from, to: of.length, skip: 0.0, volume: 60, fade: 10, beats: 2 };
        song.to = song.over(&course, from).unwrap_or(of.length);
        if let Some(next) = self.songs.iter().filter(|s| s.from > from && s.from < song.to).min_by(|a, b| a.from.total_cmp(&b.from)) {
            let (start, end) = next.span(&course);
            song.to = song.to.min(course.place(start + CROSS.min((end - start) / 2.0)).unwrap_or(of.length));
        }
        let k = self.songs.iter().take_while(|s| s.from < from).count();
        self.songs.insert(k, song);
        Some(k)
    }

    /// Lets the song `k` be heard from `from` to `to`, in a clip `length` long.
    /// If only its beginning is pulled, that is cut off or put back; if it is
    /// moved, as much of it is heard as was. It is never longer than its file.
    pub fn set_song(&mut self, k: usize, (from, mut to): (f64, f64), length: f64) {
        let course = self.course();
        let Some(song) = self.songs.get_mut(k) else { return };
        song.from = if to == song.to && from != song.from {
            let was = course.shown(song.from);
            let skip = song.skip + course.shown(from) - was;
            // It cannot begin before its beginning.
            let from = if skip < 0.0 { course.place(was - song.skip).unwrap_or(from) } else { from };
            song.skip = skip.max(0.0);
            from
        } else {
            if from != song.from {
                // Where the clip is slower, that is less of it.
                let lasts = course.shown(song.to) - course.shown(song.from);
                to = course.place(course.shown(from) + lasts).unwrap_or(length);
            }
            from
        };
        song.to = to.min(song.over(&course, song.from).unwrap_or(to));
    }

    /// Lets the song `k` begin `skip` seconds into its file.
    pub fn skip_song(&mut self, k: usize, skip: f64) {
        let course = self.course();
        let Some(song) = self.songs.get_mut(k) else { return };
        song.skip = skip.clamp(0.0, (song.length - 1.0).max(0.0));
        song.to = song.to.min(song.over(&course, song.from).unwrap_or(song.to));
    }

    /// The clip is `length` long, and was `was`: a song that went on to its
    /// end still does, and none goes on after it.
    pub(super) fn refit_songs(&mut self, was: f64, length: f64) {
        let course = self.course();
        self.songs.retain(|s| s.from < length - LEAST);
        for song in &mut self.songs {
            let to = if song.to >= was - 1e-3 { length } else { song.to.min(length) };
            song.to = to.min(song.over(&course, song.from).unwrap_or(to));
        }
    }

    /// The clip's tracks that are played, then the songs, each as loud as it
    /// is to be: for whoever plays what `hearing` gives.
    pub fn gains(&self) -> Vec<Voice> {
        let songs = self.songs.iter().map(|s| Voice { volume: s.volume, ..Voice::default() });
        self.voices.iter().take(TRACKS).cloned().chain(songs).collect()
    }

    /// What ffmpeg reads for the songs, for one who listens from `now` on.
    pub(super) fn song_inputs(&self, now: f64) -> Vec<String> {
        let course = self.course();
        self.songs.iter().flat_map(|s| s.input(&course, now)).collect()
    }

    /// The songs, their files being the inputs from `first` on, under
    /// `[voices]`, if there are any, in what lasts `length`: `[a]`, with
    /// `ends` done to all of it.
    pub(super) fn with_songs(&self, first: usize, voices: Option<&str>, length: f64, ends: &str) -> String {
        let course = self.course();
        let mut graph = match voices {
            Some(voices) => format!("[{voices}]aformat=sample_rates=48000:channel_layouts=stereo,apad=whole_dur={length:.3}[o]"),
            None => format!("anullsrc=r=48000:cl=stereo,atrim=end={length:.3}[o]"),
        };
        let mut together = "[o]".to_string();
        for (n, song) in self.songs.iter().enumerate() {
            graph += &format!(";{};[u{n}]volume={:.2}[o{n}]", song.filter(self.slopes(&course, n), &course, 0.0, first + n, &format!("u{n}")), song.volume as f64 / 100.0);
            together += &format!("[o{n}]");
        }
        graph + &format!(";{together}amix=inputs={}:normalize=0:duration=first,alimiter=limit=0.97:level=0{ends}[a]", self.songs.len() + 1)
    }

    /// The same for one who listens from `now` on, for `left` seconds: beside
    /// the voices, two channels each, as loud as they are.
    pub(super) fn beside_songs(&self, first: usize, voices: Option<&str>, now: f64, left: f64, ends: &str) -> String {
        let course = self.course();
        let mut graph = voices.map_or(String::new(), |v| format!("[{v}]apad=whole_dur={left:.3}[o];"));
        let mut side = if voices.is_some() { "[o]".to_string() } else { String::new() };
        for (n, song) in self.songs.iter().enumerate() {
            graph += &format!("{};[u{n}]apad,atrim=end={left:.3}[o{n}];", song.filter(self.slopes(&course, n), &course, now, first + n, &format!("u{n}")));
            side += &format!("[o{n}]");
        }
        let all = self.songs.len() + usize::from(voices.is_some());
        let merge = if all > 1 { format!("amerge=inputs={all}") } else { "anull".into() };
        graph + &format!("{side}{merge}{ends}[a]")
    }
}

/// A file that may be a song.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: PathBuf,
    pub name: String,
    /// The folder it is in.
    pub folder: String,
    /// In seconds since 1970.
    pub saved: u64,
}

/// Where the user has theirs.
pub fn folders() -> Vec<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let place = |name, usual: &str| set(name).or_else(|| Some(set("HOME")?.join(usual)));
    [place("XDG_MUSIC_DIR", "Music"), place("XDG_DOWNLOAD_DIR", "Downloads")].into_iter().flatten().collect()
}

/// The files in `folders` that end with one of `kinds`, newest first.
pub fn list(folders: &[PathBuf], kinds: &[&str]) -> Vec<File> {
    let mut left: Vec<(PathBuf, usize)> = folders.iter().map(|f| (f.clone(), 0)).collect();
    let (mut songs, mut looked) = (Vec::new(), 0);
    while let Some((dir, deep)) = left.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            looked += 1;
            if looked > FILES {
                break;
            }
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().to_string());
            if name.starts_with('.') {
                continue;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                if deep + 1 < DEEP {
                    left.push((path, deep + 1));
                }
                continue;
            }
            let kind = path.extension().map(|x| x.to_string_lossy().to_lowercase()).unwrap_or_default();
            // (Through a link, too: it is only read.)
            let Some(meta) = kinds.contains(&kind.as_str()).then(|| std::fs::metadata(&path).ok()).flatten().filter(|m| m.is_file()) else { continue };
            let saved = meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            let folder = dir.file_name().map(|f| f.to_string_lossy().into()).unwrap_or_default();
            songs.push(File { name: path.file_stem().map(|s| s.to_string_lossy().into()).unwrap_or_default(), path, folder, saved });
        }
    }
    songs.sort_by(|a, b| b.saved.cmp(&a.saved).then_with(|| a.path.cmp(&b.path)));
    songs.dedup_by(|a, b| a.path == b.path);
    songs
}

/// How long the song at `path` is, if it is one.
pub fn length(path: &Path) -> Option<f64> {
    let mut ask = super::command("ffprobe");
    ask.args(["-v", "error", "-select_streams", "a:0", "-show_entries", "stream=codec_type:format=duration", "-of", "json"]).arg(path);
    let v: serde_json::Value = serde_json::from_slice(&super::output(ask)?).ok()?;
    let heard = v["streams"].as_array().is_some_and(|s| !s.is_empty());
    let length = v["format"]["duration"].as_str()?.parse::<f64>().ok()?;
    (heard && length.is_finite() && length >= LEAST).then_some(length)
}

/// It by itself, to be listened to.
pub fn alone(path: &Path) -> Option<(Source, Edit)> {
    let of = Source { length: length(path)?, w: 0, h: 0, tracks: vec!["Song".into()], all: true, mixed: false, plain: true, rate: 60, bytes: 0 };
    let edit = Edit::none(&of);
    Some((of, edit))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(length: f64) -> Source {
        Source { length, w: 1280, h: 800, tracks: vec!["Game".into()], all: false, mixed: false, plain: false, rate: 60, bytes: 1_000_000 }
    }

    /// 60 seconds with a song of 40 from 10 on.
    fn with_song() -> Edit {
        let mut edit = Edit::none(&of(60.0));
        assert_eq!(edit.add_song(Path::new("/a.mp3"), 40.0, 10.0, &of(60.0)), Some(0));
        edit
    }

    fn at(edit: &Edit, k: usize) -> (f64, f64, f64) {
        let s = &edit.songs[k];
        (s.from, s.to, s.skip)
    }

    #[test]
    fn one_is_as_long_as_its_file_and_gives_way_to_the_next() {
        let add = |edit: &mut Edit, name: &str, from: f64| edit.add_song(Path::new(name), 40.0, from, &of(60.0));
        let mut edit = with_song();
        assert_eq!(at(&edit, 0), (10.0, 50.0, 0.0));
        // In the middle of one, that one ends; before one, the new one does.
        assert_eq!(add(&mut edit, "/b.mp3", 30.0), Some(1));
        assert_eq!(add(&mut edit, "/c.mp3", 0.0), Some(0));
        assert_eq!([0, 1, 2].map(|k| at(&edit, k)), [(0.0, 12.0, 0.0), (10.0, 32.0, 0.0), (30.0, 60.0, 0.0)]);
        // Where one has just begun, the new one comes after it, or has half of
        // it where there is nothing after it.
        let mut edit = with_song();
        assert_eq!(add(&mut edit, "/b.mp3", 11.0), Some(1));
        assert_eq!([0, 1].map(|k| at(&edit, k)), [(10.0, 50.0, 0.0), (48.0, 60.0, 0.0)]);
        assert_eq!(add(&mut edit, "/c.mp3", 48.5), Some(2));
        assert_eq!([1, 2].map(|k| at(&edit, k)), [(48.0, 55.25, 0.0), (53.25, 60.0, 0.0)]);
        assert_eq!(add(&mut edit, "/d.mp3", 59.9), None);
        // However little that is.
        let mut edit = Edit::none(&of(60.0));
        for _ in 0..2 {
            add(&mut edit, "/a.mp3", 56.0);
        }
        assert_eq!([0, 1].map(|k| at(&edit, k)), [(56.0, 58.5, 0.0), (57.5, 60.0, 0.0)]);
        // Asked for over and over at one place, they follow each other.
        let mut edit = Edit::none(&of(60.0));
        for _ in 0..3 {
            edit.add_song(Path::new("/a.mp3"), 20.0, 1.0, &of(60.0));
        }
        assert_eq!([0, 1, 2].map(|k| at(&edit, k)), [(1.0, 21.0, 0.0), (19.0, 39.0, 0.0), (37.0, 57.0, 0.0)]);
    }

    #[test]
    fn two_that_overlap_give_way_to_each_other_and_are_as_loud_as_one() {
        let mut edit = with_song();
        edit.add_song(Path::new("/b.mp3"), 40.0, 30.0, &of(60.0));
        edit.set_song(0, (10.0, 36.0), 60.0);
        let course = edit.course();
        let (first, second) = (edit.slopes(&course, 0), edit.slopes(&course, 1));
        assert_eq!((first.comes, first.goes, second.comes, second.goes), (1.0, 6.0, 6.0, 1.0));
        for t in [30.0, 31.0, 33.0, 35.5, 36.0] {
            let (a, b) = (first.there(t - 10.0), second.there(t - 30.0));
            assert!((a * a + b * b - 1.0).abs() < 1e-9, "{t}: {a} {b}");
        }
        // One within the other is heard beside it, as it is told to be.
        edit.set_song(0, (10.0, 60.0), 60.0);
        edit.set_song(1, (30.0, 40.0), 60.0);
        let course = edit.course();
        assert_eq!(edit.slopes(&course, 0).goes, 1.0);
        assert_eq!(edit.slopes(&course, 1).comes, 1.0);
    }

    #[test]
    fn it_goes_on_over_what_is_cut_and_slowed() {
        let mut edit = Edit::none(&of(60.0));
        edit.cut(20.0, 30.0);
        edit.pace(40.0, 60.0, 0.5);
        edit.add_song(Path::new("/a.mp3"), 40.0, 10.0, &of(60.0));
        // 10 before the cut, 10 after it, and 20 of what takes twice as long.
        assert_eq!(at(&edit, 0), (10.0, 50.0, 0.0));
        let course = edit.course();
        assert_eq!([0.0, 10.0, 25.0, 30.0, 50.0, 60.0].map(|t| course.shown(t)), [0.0, 10.0, 20.0, 20.0, 50.0, 70.0]);
        let heard = edit.songs[0].heard(&course, 25.0);
        assert_eq!((heard.after, heard.into, heard.lasts), (0.0, 15.0, 25.0));
        assert_eq!(edit.songs[0].heard(&course, 5.0).after, 5.0);
    }

    #[test]
    fn its_beginning_is_cut_off_and_put_back_and_no_more_than_that() {
        let mut edit = with_song();
        edit.set_song(0, (15.0, 50.0), 60.0);
        assert_eq!(at(&edit, 0), (15.0, 50.0, 5.0));
        edit.set_song(0, (2.0, 50.0), 60.0);
        assert_eq!(at(&edit, 0), (10.0, 50.0, 0.0));
        // Moved, it is what it was; pulled at its end, no longer than it is.
        edit.set_song(0, (15.0, 50.0), 60.0);
        edit.set_song(0, (5.0, 40.0), 60.0);
        assert_eq!(at(&edit, 0), (5.0, 40.0, 5.0));
        edit.set_song(0, (5.0, 60.0), 60.0);
        assert_eq!(at(&edit, 0), (5.0, 40.0, 5.0));
        edit.skip_song(0, 25.0);
        assert_eq!(at(&edit, 0), (5.0, 20.0, 25.0));
        edit.skip_song(0, 99.0);
        assert_eq!(edit.songs[0].skip, 39.0);
    }

    #[test]
    fn as_much_of_it_is_heard_wherever_it_is_moved() {
        let mut edit = with_song();
        edit.pace(30.0, 60.0, 0.5);
        edit.set_song(0, (10.0, 20.0), 60.0);
        edit.set_song(0, (35.0, 45.0), 60.0);
        assert_eq!(at(&edit, 0), (35.0, 40.0, 0.0));
        edit.set_song(0, (5.0, 10.0), 60.0);
        assert_eq!(at(&edit, 0), (5.0, 15.0, 0.0));
    }

    #[test]
    fn it_stays_under_a_clip_that_gets_longer_or_shorter() {
        let (own, clip) = (of(60.0), Path::new("/clip.mp4"));
        let mut edit = Edit::none(&own);
        edit.add_song(Path::new("/long.mp3"), 300.0, 10.0, &own);
        edit.append((clip, &own), Path::new("/b.mp4"), &of(20.0));
        assert_eq!(at(&edit, 0), (10.0, 80.0, 0.0));
        edit.twice((clip, &own), (60.0, 80.0));
        assert_eq!(at(&edit, 0), (10.0, 100.0, 0.0));
        assert!(edit.without(clip, |p| p == Path::new("/b.mp4")));
        assert_eq!((at(&edit, 0), edit.shots.len()), ((10.0, 60.0, 0.0), 0));
    }

    #[test]
    fn songs_are_found_newest_first_and_nothing_else_is() {
        let dir = std::env::temp_dir().join(format!("xlip-songs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Album/.hidden")).unwrap();
        let day = |n: u64| UNIX_EPOCH + std::time::Duration::from_secs(n * 86_400);
        for (name, saved) in [("old.mp3", 1), ("Album/new.FLAC", 3), ("Album/mid.ogg", 2), ("Album/cover.jpg", 4), ("Album/.hidden/x.mp3", 5), ("none", 6)] {
            std::fs::File::create(dir.join(name)).unwrap().set_modified(day(saved)).unwrap();
        }
        std::os::unix::fs::symlink(&dir, dir.join("Album/round.mp3")).unwrap();
        // One folder in another is not looked at twice over.
        let found = list(&[dir.clone(), dir.join("Album")], &KINDS);
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["new", "mid", "old"]);
        assert_eq!(found[0].folder, "Album");
        assert_eq!(length(&dir.join("old.mp3")), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
