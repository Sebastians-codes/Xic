//! Music under a clip: files of the user's own, which go on at their own speed
//! over whatever is cut, slowed or joined. Where one begins and ends is in the
//! clip's time; what is heard of it is worked out in that of what is made.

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
/// No shorter, in seconds.
const LEAST: f64 = 0.2;
/// What a song's file ends with.
const KINDS: [&str; 9] = ["mp3", "flac", "ogg", "opus", "oga", "m4a", "aac", "wav", "wma"];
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

/// What is heard of a song by one who begins to listen some way in.
struct Heard {
    /// Before it begins,
    after: f64,
    /// how much of it is over by then,
    into: f64,
    /// how long it is still heard, and is in all.
    lasts: f64,
    all: f64,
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
        let start = course.shown(self.from);
        let end = course.shown(self.to).min(start + self.length - self.skip);
        let first = start.max(now);
        Heard { after: first - now, into: first - start, lasts: (end - first).max(0.0), all: end - start }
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
    fn filter(&self, course: &Course, now: f64, k: usize, name: &str) -> String {
        let Heard { after, into, lasts, all } = self.heard(course, now);
        let fade = (self.fade as f64 / 10.0).min(all / 2.0);
        // Its fades are where they are, wherever one begins to listen.
        let fades = if fade > 0.0 && lasts > 0.0 { format!(",afade=t=in:st=0:d={fade:.3}:curve=qsin,afade=t=out:st={:.3}:d={fade:.3}:curve=qsin", all - fade) } else { String::new() };
        let begins = (after * 48_000.0).round() as u64;
        format!("[{k}:a:0]aresample=48000,aformat=sample_fmts=fltp:channel_layouts=stereo,asetpts=PTS-STARTPTS+{into:.4}/TB{fades},asetpts=PTS-STARTPTS,adelay={begins}S:all=1[{name}]")
    }
}

impl Edit {
    pub fn course(&self) -> Course {
        Course(self.joined())
    }

    /// Puts the song at `path` where the clip is at `from` or, where another
    /// is, after that, for as long as it is and there is room. Returns which
    /// it is.
    pub fn add_song(&mut self, path: &Path, length: f64, from: f64, of: &Source) -> Option<usize> {
        let free = |at: &f64| {
            let next = self.songs.iter().map(|s| s.from).filter(|f| f > at).fold(of.length, f64::min);
            next - at >= LEAST && !self.songs.iter().any(|s| (s.from..s.to).contains(at))
        };
        let from = std::iter::once(from).chain(self.songs.iter().map(|s| s.to).filter(|t| *t > from)).chain([0.0]).find(free)?;
        if self.songs.len() >= MOST || length < LEAST {
            return None;
        }
        let k = self.songs.iter().take_while(|s| s.from < from).count();
        let room = self.songs.get(k).map_or(of.length, |s| s.from);
        let mut song = Song { path: path.into(), length, from, to: room, skip: 0.0, volume: 60, fade: 10 };
        song.to = room.min(song.over(&self.course(), from).unwrap_or(room));
        self.songs.insert(k, song);
        Some(k)
    }

    /// Lets the song `k` be heard from `from` to `to`, in a clip `length` long.
    /// If only its beginning is pulled, that is cut off or put back; if it is
    /// moved, as much of it is heard as was. It is never longer than its file.
    pub fn set_song(&mut self, k: usize, (from, mut to): (f64, f64), length: f64) {
        let course = self.course();
        let room = self.songs.get(k + 1).map_or(length, |s| s.from);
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
                to = course.place(course.shown(from) + lasts).unwrap_or(room).min(room);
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
            graph += &format!(";{};[u{n}]volume={:.2}[o{n}]", song.filter(&course, 0.0, first + n, &format!("u{n}")), song.volume as f64 / 100.0);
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
            graph += &format!("{};[u{n}]apad,atrim=end={left:.3}[o{n}];", song.filter(&course, now, first + n, &format!("u{n}")));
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

/// The songs in `folders`, newest first.
pub fn list(folders: &[PathBuf]) -> Vec<File> {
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
            let Some(meta) = KINDS.contains(&kind.as_str()).then(|| std::fs::metadata(&path).ok()).flatten().filter(|m| m.is_file()) else { continue };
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

#[cfg(test)]
mod tests {
    use super::*;

    fn of(length: f64) -> Source {
        Source { length, w: 1280, h: 800, tracks: vec!["Game".into()], all: false, plain: false, bytes: 1_000_000 }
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
    fn one_is_as_long_as_its_file_or_there_is_room() {
        let mut edit = with_song();
        assert_eq!(at(&edit, 0), (10.0, 50.0, 0.0));
        // Where one is, the next comes after it, or before all where that is
        // all there is.
        assert_eq!(edit.add_song(Path::new("/b.mp3"), 40.0, 20.0, &of(60.0)), Some(1));
        assert_eq!(edit.add_song(Path::new("/c.mp3"), 40.0, 20.0, &of(60.0)), Some(0));
        assert_eq!([0, 1, 2].map(|k| at(&edit, k)), [(0.0, 10.0, 0.0), (10.0, 50.0, 0.0), (50.0, 60.0, 0.0)]);
        assert_eq!(edit.add_song(Path::new("/d.mp3"), 40.0, 20.0, &of(60.0)), None);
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
        assert_eq!((heard.after, heard.into, heard.lasts, heard.all), (0.0, 15.0, 25.0, 40.0));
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
        let found = list(&[dir.clone(), dir.join("Album")]);
        assert_eq!(found.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["new", "mid", "old"]);
        assert_eq!(found[0].folder, "Album");
        assert_eq!(length(&dir.join("old.mp3")), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
