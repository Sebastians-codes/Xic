//! xlip's clips, off the main thread: the folder, what each clip is, pictures
//! of it, playing it and making copies. ffmpeg, run as a program, reads and
//! writes the video. There while xlip is open or a copy is being made.

pub mod beat;
pub mod edit;
pub mod film;
pub mod frame;
pub mod join;
pub mod keep;
pub mod level;
pub mod note;
pub mod pasted;
mod pulled;
pub mod shots;
pub mod song;
pub mod sound;
mod stage;
pub mod store;
mod stretch;
pub mod title;
pub mod voice;

use std::io::{BufRead, BufReader, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use edit::{Edit, Source, RECORDED};
use film::Stills;
use keep::Kept;
use sound::{Gains, Player, Sound};
use stage::{Program, Stage};
use voice::Voice;

/// A clip's still, in the shape of most screens.
pub const STILL: (u32, u32) = (512, 320);
/// Pictures a second while playing here.
pub const PLAY_RATE: u32 = 30;

pub type Pixels = Arc<Vec<u32>>;

/// What a file looks like among the others.
#[derive(Clone, Debug, PartialEq)]
pub enum Look {
    /// A still of it.
    Still(Pixels),
    /// How loud each part is of what is sound alone, 0 to 1.
    Wave(Arc<[f32]>),
}

/// In how many parts that is.
const WAVE: usize = 96;

pub enum Done {
    /// What the clip is and what it looks like; `None` if it cannot be read.
    Clip { path: PathBuf, found: Option<(Source, Look)> },
    /// The picture `n` of those for the timeline that were asked for as `turn`,
    Still { turn: u64, n: u32, px: Pixels },
    /// and that there are no more.
    Stills { turn: u64 },
    /// What its tracks sound like.
    Heard { path: PathBuf, sound: Sound },
    /// The user's songs,
    Songs(Vec<song::File>),
    /// and how long one of them is, if it is one.
    Song { path: PathBuf, length: Option<f64> },
    /// A picture of the player `turn` at `at` seconds into the clip; of sound
    /// alone, that it is there and nothing to be seen.
    Frame { turn: u64, at: f64, px: Pixels },
    /// The player `turn` has come to its end.
    Played { turn: u64 },
    /// How far the copy is, 0 to 1.
    Making(f32),
    Made(Result<PathBuf, String>),
}

/// Where clips are; as xic says (`backend/clip/file.rs`).
pub fn folder() -> Option<PathBuf> {
    Some(users("XDG_VIDEOS_DIR", "Videos")?.join("Clips"))
}

/// Where what was recorded of sound alone is.
pub fn sounds() -> Option<PathBuf> {
    Some(users("XDG_MUSIC_DIR", "Music")?.join("Recordings"))
}

/// The user's folder that `variable` says, or the `usual` one.
fn users(variable: &str, usual: &str) -> Option<PathBuf> {
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    set(variable).or_else(|| Some(set("HOME")?.join(usual)))
}

/// Copies that are saved go beside the clips, in a folder of their own.
pub const COPIES: &str = "Shared";

/// What a recording is called until it is whole (`backend/clip/file.rs`).
const GROWING: &str = "recording";

/// The first track of a recording of sound alone, which is all the others
/// together (`backend/clip/apart.rs`).
const ALL: &str = "All sound";

/// Makes files of a `kind` of recordings that were cut short: their recorder,
/// which holds a lock on the file while it lives, is gone. What it wrote can
/// be played.
fn rescue(dir: &Path, kind: &str) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = e.path();
        let left = path.extension().is_some_and(|x| x == GROWING) && e.file_type().is_ok_and(|t| t.is_file());
        let Some(file) = left.then(|| std::fs::File::open(&path).ok()).flatten() else { continue };
        let whole = path.with_extension(kind);
        if file.try_lock().is_ok() && !whole.exists() {
            let _ = std::fs::rename(&path, whole);
        }
    }
}

/// The clips in `dir`, newest first.
pub fn list(dir: &Path, stars: &std::collections::BTreeSet<String>) -> Vec<Kept> {
    rescue(dir, "mp4");
    files(dir, &["mp4"], stars)
}

/// What there is of sound alone in `dir`, newest first.
pub fn list_sounds(dir: &Path, stars: &std::collections::BTreeSet<String>) -> Vec<Kept> {
    rescue(dir, "m4a");
    files(dir, &song::KINDS, stars).into_iter().map(|k| Kept { sound: true, ..k }).collect()
}

/// The files in `dir` that end with one of `kinds`, newest first.
fn files(dir: &Path, kinds: &[&str], stars: &std::collections::BTreeSet<String>) -> Vec<Kept> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut clips: Vec<Kept> = entries
        .filter(|e| e.path().extension().is_some_and(|x| kinds.contains(&&*x.to_string_lossy())))
        .filter_map(|e| {
            // Not through a link: what it leads to is not ours to delete.
            let meta = e.metadata().ok().filter(|m| m.is_file())?;
            let saved = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
            let starred = stars.contains(&*e.file_name().to_string_lossy());
            Some(Kept { path: e.path(), saved, bytes: meta.len(), starred, ..Kept::default() })
        })
        .collect();
    clips.sort_by(|a, b| b.saved.cmp(&a.saved).then_with(|| b.path.cmp(&a.path)));
    clips
}

/// A command that ends with the thread that started it, and before anything
/// else should memory run out.
fn command(program: &str) -> Command {
    let mut command = Command::new(program);
    command.stdin(Stdio::null()).stderr(Stdio::null());
    // SAFETY: between fork and exec only system calls run, with nothing
    // allocated, which is safe there.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            // A game may be running.
            libc::setpriority(libc::PRIO_PROCESS, 0, 10);
            let first = libc::open(c"/proc/self/oom_score_adj".as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
            if first >= 0 {
                libc::write(first, c"1000".as_ptr().cast(), 4);
                libc::close(first);
            }
            Ok(())
        });
    }
    command
}

fn output(mut command: Command) -> Option<Vec<u8>> {
    let done = command.output().ok().filter(|o| o.status.success())?;
    Some(done.stdout)
}

fn pixels(bytes: &[u8]) -> Vec<u32> {
    bytes.as_chunks::<4>().0.iter().map(|&c| u32::from_le_bytes(c) | 0xFF00_0000).collect()
}

/// How many pictures a second a clip is taken to have that has `measured` on
/// the whole. xic's clips have a time for each picture and no rate of their own,
/// and one that was late is not made up for. What is neither has the usual rate,
/// which shows all there is of 24 and 25 too.
fn recorded_at(measured: f64) -> u32 {
    match measured {
        m if m.is_finite() && m > 66.0 => 120,
        m if (28.0..=31.0).contains(&m) => 30,
        _ => RECORDED[0],
    }
}

/// What ffprobe says of a clip.
fn probed(text: &str) -> Option<Source> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    let streams = v["streams"].as_array()?;
    let of = |kind: &str| streams.iter().find(|s| s["codec_type"] == kind);
    // (The picture on a song's cover is none that goes on.)
    let video = of("video").filter(|v| v["disposition"]["attached_pic"] != 1);
    let side = |name: &str| video.map_or(Some(0), |v| v[name].as_u64().and_then(|n| u32::try_from(n).ok()).filter(|&n| n > 0));
    let number = |name: &str| v["format"][name].as_str()?.parse::<f64>().ok();
    let length = number("duration").filter(|l| l.is_finite() && *l > 0.0)?;
    let heard: Vec<_> = streams.iter().filter(|s| s["codec_type"] == "audio").collect();
    if video.is_none() && heard.is_empty() {
        return None;
    }
    let named = |s: &&serde_json::Value| {
        // Other programs' files say nothing worth showing there.
        let name = s["tags"]["handler_name"].as_str().filter(|n| !n.is_empty() && !n.contains("Handler"));
        name.unwrap_or("Sound").to_string()
    };
    let on = |s: &serde_json::Value| s["disposition"]["default"] == 1;
    let mut tracks: Vec<String> = heard.iter().map(named).collect();
    let mixed = video.is_none() && heard.len() > 1 && tracks[0] == ALL && on(heard[0]) && !heard[1..].iter().any(|s| on(s));
    if mixed {
        tracks.remove(0);
    }
    let plain = heard.iter().any(|s| s["codec_name"].as_str().is_some_and(|c| c.starts_with("pcm")));
    let rate = video.and_then(|v| v["avg_frame_rate"].as_str()).and_then(|r| r.split_once('/')).and_then(|(n, d)| Some(n.parse::<f64>().ok()? / d.parse::<f64>().ok()?));
    let rate = rate.map_or(RECORDED[0], recorded_at);
    let all = mixed || heard.len() > 1 && heard.iter().all(|s| on(s));
    Some(Source { length, w: side("width")?, h: side("height")?, tracks, all, mixed, plain, rate, bytes: number("size")? as u64 })
}

/// What the file at `path` is, if it is a video or sound.
pub fn probe(path: &Path) -> Option<Source> {
    let mut ask = command("ffprobe");
    ask.args(["-v", "error", "-show_entries", "stream=codec_type,codec_name,width,height,avg_frame_rate:stream_tags=handler_name:stream_disposition=default,attached_pic:format=duration,size", "-of", "json"]).arg(path);
    probed(&String::from_utf8(output(ask)?).ok()?)
}

/// One picture of `path` at `at` seconds, cropped to `size`.
fn still(path: &Path, at: f64, size: (u32, u32)) -> Option<Vec<u8>> {
    output(one_still(path, at, size)).filter(|b| b.len() == (size.0 * size.1 * 4) as usize)
}

fn one_still(path: &Path, at: f64, (w, h): (u32, u32)) -> Command {
    one_picture(path, at, &format!("scale={w}:{h}:force_original_aspect_ratio=increase:flags=area,crop={w}:{h}"))
}

/// The picture at `at` as `filter` makes it.
fn one_picture(path: &Path, at: f64, filter: &str) -> Command {
    let mut ask = command("ffmpeg");
    ask.args(["-nostdin", "-loglevel", "error", "-ss", &format!("{at:.3}"), "-i"]).arg(path);
    ask.args(["-frames:v", "1", "-vf", filter, "-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"]);
    ask
}

/// Where what was found of the clip is kept, until the clip changes.
fn cache(path: &Path) -> Option<PathBuf> {
    use std::hash::{Hash, Hasher};
    let meta = std::fs::metadata(path).ok()?;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    meta.len().hash(&mut h);
    meta.modified().ok()?.hash(&mut h);
    let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let base = set("XDG_CACHE_HOME").or_else(|| Some(set("HOME")?.join(".cache")))?;
    Some(base.join(format!("xiq/xlip/{:016x}.raw", h.finish())))
}

/// A cache file: the clip's numbers, then what it looks like, then its tracks'
/// names, a line each.
const NUMBERS: usize = 32;
/// What the last number says at least; less was written by an older xiq.
const FORM: u64 = 16;
const MIXED: u64 = 32;

fn pack(of: &Source, look: &[u8]) -> Vec<u8> {
    let mut all = Vec::with_capacity(NUMBERS + look.len());
    all.extend(of.length.to_le_bytes());
    all.extend(of.bytes.to_le_bytes());
    all.extend(of.w.to_le_bytes());
    all.extend(of.h.to_le_bytes());
    let rate = RECORDED.iter().position(|r| *r == of.rate).unwrap_or(0) as u64;
    all.extend((FORM + u64::from(of.plain) + 2 * u64::from(of.all) + 4 * rate + MIXED * u64::from(of.mixed)).to_le_bytes());
    all.extend(look);
    for name in &of.tracks {
        all.extend(name.replace('\n', " ").as_bytes());
        all.push(b'\n');
    }
    all
}

fn unpack(all: &[u8]) -> Option<(Source, &[u8])> {
    let (numbers, rest) = all.split_at_checked(NUMBERS)?;
    let long = |at: usize| numbers[at..at + 8].try_into().map(u64::from_le_bytes).ok();
    let sizes = long(16)?;
    let (look, names) = rest.split_at_checked(if sizes == 0 { WAVE * 4 } else { (STILL.0 * STILL.1 * 4) as usize })?;
    let tracks = std::str::from_utf8(names).ok()?.lines().map(String::from).collect();
    let form = long(24)?.checked_sub(FORM)?;
    let rate = *RECORDED.get((form % MIXED / 4) as usize)?;
    if !(names.is_empty() || names.ends_with(b"\n")) {
        return None;
    }
    let of = Source { length: f64::from_bits(long(0)?), bytes: long(8)?, w: sizes as u32, h: (sizes >> 32) as u32, tracks, all: form & 2 != 0, mixed: form & MIXED != 0, plain: form & 1 != 0, rate };
    Some((of, look))
}

/// What was found of the look of `of`.
fn seen(of: &Source, look: &[u8]) -> Look {
    match of.is_sound() {
        true => Look::Wave(look.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b).clamp(0.0, 1.0)).collect()),
        false => Look::Still(Arc::new(pixels(look))),
    }
}

/// How loud each part of the file at `path` is.
fn wave(path: &Path) -> Option<Vec<u8>> {
    let mut ask = command("ffmpeg");
    ask.args(["-nostdin", "-loglevel", "error", "-i"]).arg(path).args(["-map", "0:a:0", "-ac", "1", "-ar", "8000", "-f", "s16le", "pipe:1"]);
    Some(sound::bars_of(&output(ask)?, WAVE).into_iter().flat_map(f32::to_le_bytes).collect())
}

fn look(path: &Path) -> Option<(Source, Look)> {
    let cache = cache(path);
    if let Some(all) = cache.as_ref().and_then(|c| std::fs::read(c).ok()) {
        if let Some((of, look)) = unpack(&all) {
            let look = seen(&of, look);
            return Some((of, look));
        }
    }
    let of = probe(path)?;
    // The last seconds are what a clip is saved for.
    // (One of few pictures may have none from there on.)
    let look = match of.is_sound() {
        true => wave(path)?,
        false => still(path, of.length * 0.7, STILL).or_else(|| still(path, 0.0, STILL))?,
    };
    if let Some(cache) = cache {
        if let Some(dir) = cache.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(cache, pack(&of, &look));
    }
    let look = seen(&of, &look);
    Some((of, look))
}

/// Tells the main loop that something is done.
#[derive(Clone)]
struct Tell {
    done: Sender<Done>,
    wake: Arc<OwnedFd>,
}

impl Tell {
    fn say(&self, done: Done) -> bool {
        let heard = self.done.send(done).is_ok();
        // SAFETY: one byte into our own pipe; a full one wakes just as well.
        unsafe { libc::write(self.wake.as_raw_fd(), [1u8].as_ptr().cast(), 1) };
        heard
    }
}

enum Job {
    Look(Vec<PathBuf>),
    /// To what is a song, or not.
    Listen(PathBuf, Source, bool),
}

/// What is to be played: of the clip at `path`, from `at` on.
pub struct Play {
    pub path: PathBuf,
    pub of: Source,
    pub edit: Edit,
    pub at: f64,
    /// Of the pictures.
    pub size: (u32, u32),
    /// Pictures alone.
    pub quiet: bool,
}

/// What the player is asked for.
pub enum Wanted {
    Clip(Play),
    /// The picture there and nothing more.
    Picture(Play),
    /// A song, by itself.
    Song(PathBuf),
}

pub struct Worker {
    jobs: Sender<Job>,
    rx: Receiver<Done>,
    wake: OwnedFd,
    tell: Tell,
    /// The one player there is.
    stage: Arc<Stage<Wanted>>,
    /// The timeline's pictures.
    film: Arc<Stage<Stills>>,
    /// How loud what plays is.
    pub gains: Gains,
    /// The copy under way, to be stopped.
    making: Option<Arc<AtomicBool>>,
}

impl Worker {
    pub fn spawn() -> Option<Self> {
        let mut fds = [0i32; 2];
        // SAFETY: two numbers for the kernel to fill in.
        if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) } != 0 {
            return None;
        }
        // SAFETY: descriptors the kernel just gave us.
        let (wake, wake_w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        let (jobs, rx_jobs) = channel::<Job>();
        let (done, rx) = channel();
        let tell = Tell { done, wake: Arc::new(wake_w) };
        let telling = tell.clone();
        let work = move || {
            for job in rx_jobs {
                match job {
                    Job::Look(paths) => {
                        for path in paths {
                            let found = look(&path);
                            if !telling.say(Done::Clip { path, found }) {
                                return;
                            }
                        }
                    }
                    Job::Listen(path, of, song) => {
                        let sound = sound::listen(&path, &of, song);
                        telling.say(Done::Heard { path, sound });
                    }
                }
            }
        };
        std::thread::Builder::new().name("xiq-xlip".into()).spawn(work).ok()?;
        let (stage, gains) = (Arc::<Stage<Wanted>>::default(), Gains::default());
        let (plays, heard, telling) = (stage.clone(), gains.clone(), tell.clone());
        let play = move || {
            while let Some((turn, wanted)) = plays.next() {
                perform(&plays, turn, wanted, &heard, &telling);
            }
        };
        std::thread::Builder::new().name("xiq-xlip-play".into()).spawn(play).ok()?;
        let film = Arc::<Stage<Stills>>::default();
        let (asked, telling) = (film.clone(), tell.clone());
        let look = move || {
            while let Some((turn, wanted)) = asked.next() {
                film::perform(&asked, turn, &wanted, &telling);
            }
        };
        std::thread::Builder::new().name("xiq-xlip-film".into()).spawn(look).ok()?;
        Some(Worker { jobs, rx, wake, tell, stage, film, gains, making: None })
    }

    pub fn fd(&self) -> RawFd {
        self.wake.as_raw_fd()
    }

    pub fn take(&self) -> Vec<Done> {
        let mut sink = [0u8; 64];
        // SAFETY: reads into our own memory from our own pipe.
        while unsafe { libc::read(self.wake.as_raw_fd(), sink.as_mut_ptr().cast(), sink.len()) } > 0 {}
        self.rx.try_iter().collect()
    }

    pub fn look(&self, paths: Vec<PathBuf>) {
        let _ = self.jobs.send(Job::Look(paths));
    }

    /// Finds out all about the sound of a file, which may be a `song`.
    pub fn hear(&self, path: PathBuf, of: Source, song: bool) {
        let _ = self.jobs.send(Job::Listen(path, of, song));
    }

    /// Looks for the user's songs.
    pub fn songs(&self) {
        self.aside(|| Done::Songs(song::list(&song::folders(), &song::KINDS)));
    }

    /// Looks how long the one at `path` is.
    pub fn song(&self, path: PathBuf) {
        self.aside(move || Done::Song { length: song::length(&path), path });
    }

    /// Beside what else is to be done, as someone waits for it.
    fn aside(&self, work: impl FnOnce() -> Done + Send + 'static) {
        let tell = self.tell.clone();
        let _ = std::thread::Builder::new().name("xiq-xlip-song".into()).spawn(move || tell.say(work()));
    }

    /// Looks for these pictures, in place of those asked for before. Returns
    /// the turn they are of.
    pub fn film(&self, what: Stills) -> u64 {
        self.film.ask(what)
    }

    /// Stops the player; what it still sends is of an old turn.
    pub fn stop(&self) -> u64 {
        self.stage.stop()
    }

    /// Plays it, or shows only the picture there, in place of what was asked
    /// for before. Returns the turn its pictures are of.
    pub fn play(&self, what: Play, only_one: bool) -> u64 {
        self.gains.set(&what.edit.gains());
        self.stage.ask(if only_one { Wanted::Picture(what) } else { Wanted::Clip(what) })
    }

    /// The song at `path` is heard in place of what plays.
    pub fn listen(&self, path: PathBuf) -> u64 {
        self.gains.set(&[Voice::default()]);
        self.stage.ask(Wanted::Song(path))
    }

    /// Makes a copy of `path` as `edit` says; one at a time.
    pub fn make(&mut self, path: PathBuf, edit: Edit, of: Source, to: PathBuf) -> bool {
        if self.making.is_some() {
            return false;
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.making = Some(stop.clone());
        let tell = self.tell.clone();
        let make = move || {
            let mut edit = edit;
            edit.listen();
            let made = copy(&path, &edit, &of, &to, &stop, |far| {
                tell.say(Done::Making(far));
            });
            tell.say(Done::Made(made.map(|()| to)));
        };
        std::thread::Builder::new().name("xiq-xlip-make".into()).spawn(make).is_ok()
    }

    /// The copy is made, or was given up.
    pub fn made(&mut self) {
        self.making = None;
    }

    pub fn cancel(&self) {
        if let Some(stop) = &self.making {
            stop.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stage.close();
        self.film.close();
        self.cancel();
    }
}

/// How long after it is handed over a sound is heard: the pictures wait for it.
const LAG: Duration = Duration::from_millis(60);

/// Plays what is `wanted`, until it is over or something else is.
fn perform(stage: &Arc<Stage<Wanted>>, turn: u64, wanted: Wanted, gains: &Gains, tell: &Tell) {
    let still_wanted = || stage.wants(turn);
    let only_one = matches!(wanted, Wanted::Picture(_));
    let Play { path, of, edit, at, size, quiet } = match wanted {
        Wanted::Clip(what) | Wanted::Picture(what) => what,
        Wanted::Song(path) => {
            if let Some(player) = song::alone(&path).and_then(|(of, edit)| Player::new(stage, turn, &path, &edit, &of, 0.0)) {
                player.play(gains, Some, still_wanted);
            }
            tell.say(Done::Played { turn });
            return;
        }
    };
    if of.is_sound() {
        let nothing = Pixels::default();
        let say = |at| tell.say(Done::Frame { turn, at, px: nothing.clone() });
        if only_one {
            say(at);
            return;
        }
        let player = if quiet { None } else { Player::new(stage, turn, &path, &edit, &of, at) };
        std::thread::scope(|threads| {
            if let Some(player) = player {
                threads.spawn(|| player.play(gains, |s| edit.place(at, s), still_wanted));
            }
            go_along(&edit, at, still_wanted, say);
        });
        tell.say(Done::Played { turn });
        return;
    }
    if only_one {
        let whole = |b: &Vec<u8>| b.len() == (size.0 * size.1 * 4) as usize;
        // Of what is seen then, in the shape of `size`.
        let seen = edit.show(&of, (at, at), size, "bilinear", "n");
        let seen = if seen.is_empty() { ",null".into() } else { seen };
        let (from, place, alike) = edit.seen_in(&path, &of, at);
        if let Some(px) = stage.output(turn, one_picture(from, place, &format!("{alike}{}", &seen[1..]))).filter(whole) {
            tell.say(Done::Frame { turn, at, px: Arc::new(pixels(&px)) });
        }
        return;
    }
    let start = |args: Vec<String>| {
        let mut command = command("ffmpeg");
        command.args(args).stdout(Stdio::piped());
        stage.start(turn, command)
    };
    let mut programs = edit.playing(&path, &of, at, size, PLAY_RATE).into_iter();
    let first = programs.next().and_then(|(args, count)| Some((start(args)?, count)));
    if let Some(first) = first {
        let player = if quiet { None } else { Player::new(stage, turn, &path, &edit, &of, at) };
        std::thread::scope(|threads| {
            // With the first picture, so that both begin together.
            let mut player = player;
            let begin = || {
                if let Some(player) = player.take() {
                    threads.spawn(|| player.play(gains, |s| edit.place(at, s), still_wanted));
                }
            };
            let next = || programs.next().and_then(|(args, count)| Some((start(args)?, count)));
            show((first, next), &edit, at, size, still_wanted, begin, |at, px| tell.say(Done::Frame { turn, at, px }));
        });
    }
    tell.say(Done::Played { turn });
}

/// Tells where `edit` is as it plays from `at` on, as often as there would be
/// pictures, until its end or for as long as it is wanted.
fn go_along(edit: &Edit, at: f64, wanted: impl Fn() -> bool, say: impl Fn(f64) -> bool) {
    let start = Instant::now() + LAG;
    for n in 0u64.. {
        let since = n as f64 / PLAY_RATE as f64;
        let Some(place) = edit.place(at, since) else { return };
        std::thread::sleep((start + Duration::from_secs_f64(since)).saturating_duration_since(Instant::now()));
        if !wanted() || !say(place) {
            return;
        }
    }
}

/// So many pictures before one stretch is over the program for the next is
/// started, to have its first ones ready.
const AHEAD: u64 = 3 * PLAY_RATE as u64;

/// A program that shows a stretch, and how many pictures that has.
type Showing = (Program<Wanted>, Option<u64>);

/// Hands on each picture that the first program writes, and those that `next`
/// starts, when it is due, for as long as it is wanted.
fn show((first, mut next): (Showing, impl FnMut() -> Option<Showing>), edit: &Edit, at: f64, (w, h): (u32, u32), wanted: impl Fn() -> bool, mut begin: impl FnMut(), mut say: impl FnMut(f64, Pixels) -> bool) {
    let mut bytes = vec![0u8; (w * h * 4) as usize];
    let mut start = None;
    let mut n = 0u64;
    let mut now = Some(first);
    while let Some((mut from, count)) = now.take() {
        let Some(mut out) = from.stdout.take() else { break };
        let until = count.map(|c| n + c);
        while until != Some(n) {
            if now.is_none() && until.is_some_and(|u| u - n <= AHEAD) {
                now = next();
            }
            if !wanted() || out.read_exact(&mut bytes).is_err() {
                return;
            }
            let shown = n as f64 / PLAY_RATE as f64;
            begin();
            let due = *start.get_or_insert_with(|| Instant::now() + LAG) + Duration::from_secs_f64(shown);
            std::thread::sleep(due.saturating_duration_since(Instant::now()));
            let Some(place) = edit.place(at, shown) else { return };
            if !wanted() || !say(place, Arc::new(pixels(&bytes))) {
                return;
            }
            n += 1;
        }
    }
}

/// Makes the copy under another name until it is whole: on the GPU, else on
/// the CPU, and again at a lower rate while it is larger than asked for.
fn copy(from: &Path, edit: &Edit, of: &Source, to: &Path, stop: &AtomicBool, say: impl Fn(f32)) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let part = to.with_extension("part");
    // There for as long as ffmpeg may read them.
    let titles = if of.is_sound() { Vec::new() } else { edit.titles(of) };
    let feeds = edit.feeds(of, from, &titles);
    let colours = if feeds.is_empty() { Vec::new() } else { colours(from) };
    let mut less = 1.0;
    let mut gpu = true;
    let made = loop {
        // (What is said of its first input comes first.)
        let args = [colours.clone(), edit.arguments(of, from, &part, gpu, less, &titles)].concat();
        match run(args, &feeds, edit.length(), stop, &say) {
            Ok(()) => {}
            Err(_) if gpu && !stop.load(Ordering::Relaxed) => {
                gpu = false;
                continue;
            }
            Err(why) => break Err(why),
        }
        let size = std::fs::metadata(&part).map_or(0, |m| m.len());
        match edit.most() {
            Some(most) if size > most && less > 0.2 => less *= most as f64 / size as f64 * 0.95,
            Some(most) if size > most => break Err("it cannot be made that small: cut it, or pick a lower size".into()),
            _ => break std::fs::rename(&part, to).map_err(|e| e.to_string()),
        }
    };
    if made.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    made
}

/// How the colours of `path` are written down, for a reader of its raw
/// pictures, which do not say.
fn colours(path: &Path) -> Vec<String> {
    let mut ask = command("ffprobe");
    ask.args(["-v", "error", "-select_streams", "v:0", "-show_entries", "stream=color_range,color_space,color_transfer,color_primaries", "-of", "default=nw=1"]).arg(path);
    let said = output(ask).and_then(|s| String::from_utf8(s).ok()).unwrap_or_default();
    let names = [("color_range", "-color_range"), ("color_space", "-colorspace"), ("color_transfer", "-color_trc"), ("color_primaries", "-color_primaries")];
    let said = said.lines().filter_map(|l| l.split_once('=')).filter(|(_, value)| !["unknown", "N/A", "reserved"].contains(value));
    said.filter_map(|(name, value)| Some([names.iter().find(|n| n.0 == name)?.1.to_string(), value.to_string()])).flatten().collect()
}

/// Runs each of `feeds` in turn, all writing to `to`.
fn feed(feeds: &[Vec<String>], to: ChildStdin, stop: &AtomicBool) -> Result<(), String> {
    let to = OwnedFd::from(to);
    // Room for a part of a picture, not for a few lines of one.
    // SAFETY: a number for a pipe of ours.
    unsafe { libc::fcntl(to.as_raw_fd(), libc::F_SETPIPE_SZ, 1 << 20) };
    for args in feeds {
        if stop.load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        let mut command = command("ffmpeg");
        command.args(args).stdout(to.try_clone().map_err(|e| e.to_string())?).stderr(Stdio::piped());
        let done = command.output().map_err(|e| format!("ffmpeg: {e}"))?;
        if !done.status.success() {
            return Err(String::from_utf8_lossy(&done.stderr).lines().last().unwrap_or("ffmpeg failed").into());
        }
    }
    Ok(())
}

/// Runs the ffmpeg that makes a copy, with the pictures that `feeds` hand it,
/// if there are any.
fn run(args: Vec<String>, feeds: &[Vec<String>], length: f64, stop: &AtomicBool, say: &impl Fn(f32)) -> Result<(), String> {
    let mut command = command("ffmpeg");
    command.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    if !feeds.is_empty() {
        command.stdin(Stdio::piped());
    }
    let mut child = command.spawn().map_err(|e| format!("ffmpeg: {e}"))?;
    let (to, said, out) = (child.stdin.take(), child.stderr.take(), child.stdout.take());
    std::thread::scope(|threads| {
        let fed = to.map(|to| threads.spawn(|| feed(feeds, to, stop)));
        // Read beside its progress: with a full pipe it would wait for us.
        let why = threads.spawn(|| {
            let mut text = String::new();
            let _ = said.map(|mut s| s.read_to_string(&mut text));
            text
        });
        for line in out.into_iter().flat_map(|out| BufReader::new(out).lines().map_while(Result::ok)) {
            if stop.load(Ordering::Relaxed) {
                let _ = child.kill();
                break;
            }
            let at = line.strip_prefix("out_time_us=").and_then(|t| t.parse::<f64>().ok());
            if let Some(at) = at {
                say((at / 1e6 / length.max(edit::LEAST)).clamp(0.0, 1.0) as f32);
            }
        }
        let ended = child.wait().map_err(|e| e.to_string())?;
        let why = why.join().unwrap_or_default();
        let fed = fed.map_or(Ok(()), |f| f.join().unwrap_or_else(|_| Err("ffmpeg failed".into())));
        if stop.load(Ordering::Relaxed) {
            return Err("stopped".into());
        }
        if !ended.success() {
            return Err(why.lines().last().unwrap_or("ffmpeg failed").to_string());
        }
        // Without all of its pictures it ends well, but too soon.
        fed
    })
}

#[cfg(test)]
mod tests;
