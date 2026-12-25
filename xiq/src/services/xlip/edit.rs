//! What is to be made of a clip: the parts kept, how fast, how large. Pure:
//! an edit in, ffmpeg's arguments out. The original is only ever read.

use std::path::Path;

use super::frame::{Frame, Zoom, SHAPES};
use super::join::{self, Piece, Way};
use super::shots::{Input, Shot, THREADS};
use super::song::Song;
use super::stretch::{self, Stretch};
use super::title::{Text, Title};
use super::voice::Voice;

/// Heights a copy can have; those not below the clip's own are left out.
pub const HEIGHTS: [u32; 3] = [1440, 1080, 720];
pub const SPEEDS: [f64; 7] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];
/// Pictures a second a copy can have; the last only of clips that have as many.
pub const RATES: [u32; 4] = [24, 30, 60, 120];
/// Those a clip is taken to have, the usual one first.
pub const RECORDED: [u32; 3] = [60, 120, 30];
/// Shorter is no clip.
pub const LEAST: f64 = 0.1;
/// Bits a second for the sound, where there is any, and of sound alone.
const SOUND: f64 = 160_000.0;
const ALONE: f64 = 192_000.0;
/// Of a wanted size, what the pictures may take: the rest is the file's own
/// and what an encoder misses by.
const SHARE: f64 = 0.94;
const LEAST_BITS: f64 = 100_000.0;

/// A clip as it was saved.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Source {
    pub length: f64,
    /// Nothing by nothing if it is of sound alone.
    pub w: u32,
    pub h: u32,
    /// Whose sound each of its tracks is, the game's first.
    pub tracks: Vec<String>,
    /// All of them are meant to be heard, not the first alone.
    pub all: bool,
    /// The file has one more before them, of all of them together, for those
    /// that play only the first (xic's `backend/clip/apart.rs`).
    pub mixed: bool,
    /// They are as they were recorded, which not every program plays.
    pub plain: bool,
    /// Pictures a second, as many as there may be: one of `RECORDED`.
    pub rate: u32,
    pub bytes: u64,
}

impl Source {
    /// There is nothing to be seen of it.
    pub fn is_sound(&self) -> bool {
        self.w == 0
    }

    /// Which of the file's own tracks of sound the track `k` is.
    pub fn stream(&self, k: usize) -> usize {
        k + usize::from(self.mixed)
    }

    /// What a copy of it ends with.
    pub fn kind(&self) -> &'static str {
        if self.is_sound() { "mp3" } else { "mp4" }
    }
}

/// A part that is left out, and how what is before it gives way to what is
/// after it. One of no length is a split: nothing is missing there, but its
/// sides are parts of their own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub from: f64,
    pub to: f64,
    pub way: Way,
    /// How long that takes, one of `join::TAKES`.
    pub takes: u32,
}

/// A split is found again this near to it, which is less than a picture.
const NEAR: f64 = 0.008;

impl Cut {
    fn split(at: f64) -> Self {
        Cut { from: at, to: at, way: Way::Cut, takes: 5 }
    }

    pub fn is_split(&self) -> bool {
        self.to <= self.from
    }

    /// Nothing is seen of it in what is made.
    fn is_mere(&self) -> bool {
        self.is_split() && self.way == Way::Cut
    }
}

/// Adds `new`; those that touch become one, and go as the first of them did
/// that went in a way of its own.
pub(super) fn join(cuts: &mut Vec<Cut>, mut new: Cut) {
    let mut joined = Vec::new();
    for &cut in cuts.iter() {
        if cut.to < new.from || cut.from > new.to {
            joined.push(cut);
        } else {
            let how = if new.way == Way::Cut { cut } else { new };
            new = Cut { from: new.from.min(cut.from), to: new.to.max(cut.to), ..how };
        }
    }
    joined.push(new);
    joined.sort_by(|p, q| p.from.total_cmp(&q.from));
    *cuts = joined;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quality {
    /// As good as the clip is.
    Best,
    Megabits(u32),
    /// The file no larger than this many MB.
    Megabytes(u32),
}

/// What the parts are drawn on.
struct Canvas<'a> {
    of: &'a Source,
    /// Where in the clip they are counted from.
    since: f64,
    size: (u32, u32),
    /// ffmpeg's name for how they are made that large.
    how: &'static str,
    /// Pictures a second.
    rate: u32,
    /// Where each part's pictures come from, as a graph begins with it, and
    /// at what time in the parts' that is.
    from: Vec<(String, f64)>,
    /// What is written on them, and which input the first of those is.
    titles: (&'a [Title], usize),
}

/// A part of the clip that is kept, and how fast it goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    pub from: f64,
    pub to: f64,
    pub speed: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    /// The files it is put together of; none: it is the clip itself.
    pub shots: Vec<Shot>,
    pub start: f64,
    pub end: f64,
    /// Parts left out, in order and apart.
    pub cuts: Vec<Cut>,
    /// Tenths of a second it takes to come out of black, and to go into it.
    pub opens: u32,
    pub closes: u32,
    pub speed: f64,
    /// Parts that go at a speed of their own, in order and apart.
    pub paces: Vec<Pace>,
    /// What of the picture is seen, and parts where that is less, in order and
    /// apart.
    pub frame: Frame,
    pub zooms: Vec<Zoom>,
    /// What is written on it; of two at a time, the later one is over the
    /// other.
    pub texts: Vec<Text>,
    /// The lines of the copy; `None`: the clip's own.
    pub height: Option<u32>,
    pub rate: u32,
    pub quality: Quality,
    /// For each of the clip's tracks.
    pub voices: Vec<Voice>,
    /// The files are made equally loud, if they are several.
    pub even: bool,
    /// Music under them; two that overlap give way to each other.
    pub songs: Vec<Song>,
}

impl Edit {
    /// With the tracks the file says are to be heard. Of a game that is the
    /// first alone: the others may be of people who do not know that they are
    /// in a clip.
    pub fn none(of: &Source) -> Self {
        let voices = (0..of.tracks.len()).map(|k| Voice { on: k == 0 || of.all, ..Voice::default() }).collect();
        Edit { shots: Vec::new(), start: 0.0, end: of.length, cuts: Vec::new(), opens: 0, closes: 0, speed: 1.0, paces: Vec::new(), frame: Frame::default(), zooms: Vec::new(), texts: Vec::new(), height: None, rate: of.rate, quality: Quality::Best, voices, even: true, songs: Vec::new() }
    }

    /// The clip's file will do as it is: nothing is asked for, and all in it
    /// can be played anywhere and is meant to be heard.
    pub fn is_the_file(&self, of: &Source) -> bool {
        self.asked().is_none(of) && of.tracks.len() <= 1 && !of.plain
    }

    /// It without what only helps to edit it: two that are alike in this make
    /// the same copy.
    pub fn asked(&self) -> Edit {
        let mut asked = self.clone();
        asked.cuts.retain(|c| !c.is_mere());
        asked.texts.retain(|t| !t.is_blank());
        asked
    }

    /// It as if all of the clip were kept, and it were one file.
    pub fn uncut(&self, of: &Source) -> Edit {
        Edit { shots: Vec::new(), start: 0.0, end: of.length, cuts: Vec::new(), ..self.clone() }
    }

    /// The pictures are the clip's own.
    fn keeps_pictures(&self, of: &Source) -> bool {
        Edit { voices: Vec::new(), songs: Vec::new(), ..self.asked() } == Edit { voices: Vec::new(), ..Edit::none(of) }
    }

    /// The tracks to be heard, and how loud.
    fn heard(&self) -> Vec<(usize, &Voice)> {
        self.voices.iter().enumerate().filter(|(_, v)| v.on && v.volume > 0).collect()
    }

    /// Something is heard in the copy.
    pub fn sounds(&self) -> bool {
        !self.heard().is_empty() || !self.songs.is_empty()
    }

    /// Bits a second the sound takes.
    fn sound(&self) -> f64 {
        if self.sounds() { SOUND } else { 0.0 }
    }

    /// Nothing is asked for: the clip itself will do.
    pub fn is_none(&self, of: &Source) -> bool {
        *self == Edit::none(of)
    }

    /// Moves the start to `at`, short of the end.
    pub fn set_start(&mut self, at: f64) {
        self.start = at.clamp(0.0, (self.end - LEAST).max(0.0));
    }

    pub fn set_end(&mut self, at: f64, of: &Source) {
        self.end = at.clamp((self.start + LEAST).min(of.length), of.length);
    }

    /// Leaves out what lies between `a` and `b`, unless too little would be
    /// left. Cuts that touch become one.
    pub fn cut(&mut self, a: f64, b: f64) -> bool {
        let (a, b) = (a.min(b).max(self.start), a.max(b).min(self.end));
        if b - a < LEAST {
            return false;
        }
        let before = self.cuts.clone();
        join(&mut self.cuts, Cut { from: a, to: b, way: Way::Cut, takes: 5 });
        if self.kept().is_empty() {
            self.cuts = before;
            return false;
        }
        true
    }

    /// The split at `at`, if there is one.
    pub fn split_at(&self, at: f64) -> Option<usize> {
        self.cuts.iter().position(|c| c.is_split() && (c.from - at).abs() < NEAR)
    }

    /// Makes two parts of what is at `at`; false where one of them would be
    /// next to nothing, or nothing is kept.
    pub fn split(&mut self, at: f64) -> bool {
        let fits = self.piece(at).is_some_and(|(a, b)| at - a >= NEAR && b - at >= NEAR);
        if fits {
            self.cuts.push(Cut::split(at));
            self.cuts.sort_by(|p, q| p.from.total_cmp(&q.from));
        }
        fits
    }

    /// Everywhere that something begins or ends, in order.
    pub fn edges(&self) -> Vec<f64> {
        let mut edges = vec![self.start, self.end];
        edges.extend(self.cuts.iter().flat_map(|c| [c.from, c.to]));
        edges.extend(self.paces.iter().flat_map(|p| [p.from, p.to]));
        edges.retain(|e| (self.start..=self.end).contains(e));
        edges.sort_by(f64::total_cmp);
        edges.dedup_by(|a, b| (*a - *b).abs() < NEAR);
        edges
    }

    /// The part that `at` is in, from one edge to the next; `None` where
    /// nothing is kept.
    pub fn piece(&self, at: f64) -> Option<(f64, f64)> {
        let edges = self.edges();
        let after = edges.iter().position(|e| *e > at)?;
        let (a, b) = (*edges.get(after.checked_sub(1)?)?, edges[after]);
        let middle = (a + b) / 2.0;
        (!self.cuts.iter().any(|c| (c.from..c.to).contains(&middle))).then_some((a, b))
    }

    /// Leaves out all but what lies between `a` and `b`.
    pub fn keep_only(&mut self, a: f64, b: f64, of: &Source) {
        self.set_start(a.min(b));
        self.set_end(a.max(b), of);
    }

    /// It with nothing but what lies in `spans`, which are in order; how all of
    /// it begins and ends is not how they do.
    pub fn only(&self, spans: &[(f64, f64)], of: &Source) -> Edit {
        let mut only = Edit { opens: 0, closes: 0, ..self.clone() };
        for two in spans.windows(2) {
            only.cut(two[0].1, two[1].0);
        }
        if let (Some(first), Some(last)) = (spans.first(), spans.last()) {
            only.keep_only(first.0, last.1, of);
        }
        only
    }

    /// Nothing else is heard but that track, or else but that song.
    pub fn hear_only(&mut self, track: Option<usize>, song: Option<usize>) {
        self.voices.iter_mut().enumerate().for_each(|(k, v)| v.on = track == Some(k));
        self.songs = song.and_then(|k| self.songs.get(k).cloned()).into_iter().collect();
    }

    /// Lets what lies between `a` and `b` go at a speed of its own; where
    /// others did, they give way.
    pub fn pace(&mut self, a: f64, b: f64, speed: f64) {
        let (a, b) = (a.min(b).max(0.0), a.max(b));
        if b - a < LEAST {
            return;
        }
        let mut left = Vec::new();
        for pace in &self.paces {
            let around = [Pace { to: pace.to.min(a), ..*pace }, Pace { from: pace.from.max(b), ..*pace }];
            left.extend(around.into_iter().filter(|p| p.to - p.from >= LEAST));
        }
        if speed != self.speed {
            left.push(Pace { from: a, to: b, speed });
        }
        left.sort_by(|p, q| p.from.total_cmp(&q.from));
        self.paces = left;
    }

    /// How fast the clip goes at `t`.
    pub fn speed_at(&self, t: f64) -> f64 {
        self.paces.iter().find(|p| (p.from..p.to).contains(&t)).map_or(self.speed, |p| p.speed)
    }

    /// The parts kept, each with one speed.
    fn pieces(&self) -> Vec<Pace> {
        // Each is of one file, too.
        let seams = self.seams();
        let mut pieces: Vec<Pace> = Vec::new();
        for (start, end) in self.kept() {
            let mut at = start;
            while at < end {
                let speed = self.speed_at(at);
                let bounds = self.paces.iter().flat_map(|p| [p.from, p.to]).chain(seams.iter().copied());
                let to = bounds.filter(|b| *b > at).fold(end, f64::min);
                match pieces.last_mut() {
                    // Less than a picture is no part: it goes with the last.
                    _ if to - at < 0.02 && seams.contains(&at) => {}
                    Some(last) if at > start && to - at < 0.02 => last.to = to,
                    _ => pieces.push(Pace { from: at, to, speed }),
                }
                at = to;
            }
        }
        pieces
    }

    /// The same, and how each follows the one before.
    pub(super) fn joined(&self) -> Vec<Piece> {
        let mut joined: Vec<Piece> = Vec::new();
        for pace in self.pieces() {
            let mut piece = Piece { pace, way: Way::Cut, over: 0.0 };
            if let Some(last) = joined.last() {
                let cut = self.cuts.iter().find(|c| c.way != Way::Cut && c.from >= last.pace.to - 1e-6 && c.to <= pace.from + 1e-6);
                if let Some(cut) = cut {
                    piece.way = cut.way;
                    piece.over = join::fitting(cut.takes as f64 / 10.0, last.lasts(), piece.lasts());
                }
            }
            joined.push(piece);
        }
        joined
    }

    /// The parts kept, in order.
    pub fn kept(&self) -> Vec<(f64, f64)> {
        let mut at = self.start;
        let mut kept = Vec::new();
        for (a, b) in self.cuts.iter().filter(|c| !c.is_mere()).map(|c| (c.from, c.to)).chain([(self.end, self.end)]) {
            let to = a.min(self.end);
            if to - at >= LEAST {
                kept.push((at, to));
            }
            at = at.max(b);
        }
        kept
    }

    /// The clip's own time after `at` that is kept, for a player to go on at.
    pub fn next_kept(&self, at: f64) -> Option<f64> {
        self.kept().into_iter().find(|k| at < k.1).map(|k| at.max(k.0))
    }

    /// How long what is made of it lasts.
    pub fn length(&self) -> f64 {
        join::length(&self.joined())
    }

    /// Bits a second for the pictures.
    fn bits(&self, of: &Source) -> f64 {
        let own = of.bytes as f64 * 8.0 / of.length.max(LEAST);
        match self.quality {
            Quality::Megabits(m) => m as f64 * 1e6,
            Quality::Megabytes(m) => {
                let all = m as f64 * 8e6 * SHARE / self.length().max(LEAST);
                (all - self.sound()).clamp(LEAST_BITS, own.max(LEAST_BITS))
            }
            Quality::Best => {
                // As many for each pixel as the clip has.
                let ((w, h), all) = (self.size(of), of.w as f64 * of.h as f64);
                own * (w as f64 * h as f64 / all.max(1.0)).min(1.0)
            }
        }
    }

    /// About how large the file gets.
    pub fn bytes(&self, of: &Source) -> u64 {
        if of.is_sound() {
            return if self.is_the_file(of) { of.bytes } else { (ALONE * self.length() / 8.0) as u64 };
        }
        if self.keeps_pictures(of) {
            return of.bytes;
        }
        ((self.bits(of) + self.sound()) * self.length() / 8.0) as u64
    }

    /// The voices wanted as one sound, `[m]`, from `inputs`, the first of which
    /// is ffmpeg's `first`.
    fn mixed(&self, of: &Source, inputs: &[Input], first: usize) -> String {
        let heard = self.heard();
        let mut graph = String::new();
        let mut together = String::new();
        for (n, (k, voice)) in heard.iter().enumerate() {
            let own = format!("[{first}:a:{}]", of.stream(*k));
            let from = if self.shots.is_empty() { own } else { format!("{}[l{k}]", self.track(of, inputs, first, 0.0, *k, &format!("l{k}"))) };
            graph += &format!("{from}{}[s{n}];", voice.filter(of.length));
            together += &format!("[s{n}]");
        }
        // Too loud together, they are held back rather than cut off.
        graph + &format!("{together}amix=inputs={}:normalize=0:duration=longest,alimiter=limit=0.97:level=0[m]", heard.len())
    }

    /// The parts of `pieces` as they are put together: of the pictures, and of
    /// the sound `[m]` if there is any, `[j]` and `[k]`.
    fn put_together(&self, pieces: &[Piece], pictures: Option<Canvas>, sound: bool) -> String {
        let mut parts = Vec::new();
        if sound {
            let names: String = (0..pieces.len()).map(|n| format!("[m{n}]")).collect();
            parts.push(format!("[m]asplit={}{names}", pieces.len()));
        }
        for (n, piece) in pieces.iter().enumerate() {
            let Pace { from, to, speed } = piece.pace;
            if let Some(on) = &pictures {
                let shown = self.show(on.of, (on.since + from, on.since + to), on.size, on.how, &format!("w{n}"));
                let part = (on.since + from, on.since + to);
                let written: String = on.titles.0.iter().enumerate().map(|(k, t)| t.over(on.titles.1 + k, part, &format!("w{n}t{k}"))).collect();
                let slowed = if speed == 1.0 { String::new() } else { format!(",setpts=PTS/{speed}") };
                let (head, since) = &on.from[n];
                let (from, to) = ((from - since).max(0.0), to - since);
                parts.push(format!("{head}trim={from:.3}:{to:.3},setpts=PTS-STARTPTS{shown}{written}{slowed}[v{n}]"));
            }
            if sound {
                let smooth = join::smooth(piece, pieces.get(n + 1), n == 0);
                parts.push(format!("[m{n}]atrim={from:.3}:{to:.3},asetpts=PTS-STARTPTS{}{smooth}[a{n}]", tempo(speed)));
            }
        }
        let mut graph = parts.join(";");
        if let Some(on) = pictures {
            graph += &join::pictures(pieces, on.rate);
        }
        if sound {
            graph += &join::sounds(pieces);
        }
        graph
    }

    /// Out of black at the beginning, and into it at the end, of the pictures
    /// or the sound of what lasts `length` and has come `after` its beginning.
    fn ends(&self, filter: &str, length: f64, whole: bool) -> String {
        let mut ends = String::new();
        if self.opens > 0 && whole {
            ends += &format!(",{filter}=t=in:d={:.1}", self.opens as f64 / 10.0);
        }
        if self.closes > 0 {
            let lasts = self.closes as f64 / 10.0;
            ends += &format!(",{filter}=t=out:st={:.3}:d={lasts:.1}", (length - lasts).max(0.0));
        }
        ends
    }

    /// The stretches of `pieces`, which are counted from `since` on: one,
    /// unless there are more than two files.
    fn stretches(&self, clip: &Path, since: f64, pieces: &[Piece], rate: u32) -> Vec<Stretch> {
        let inputs = self.inputs(clip, since, &spans(pieces));
        stretch::stretches(pieces, rate, |p| Edit::input_at(&inputs, since + middle(p)))
    }

    /// How all of what is made begins and ends, `length` long, as far as that
    /// is in `stretch`, whose pictures `[j]` are.
    fn ends_in(&self, stretch: &Stretch, length: f64, whole: bool) -> String {
        let ends = self.ends("fade", length, whole);
        let first = stretch.first;
        let ends = if first == 0 || ends.is_empty() { ends } else { format!(",setpts=PTS+{first}{ends},setpts=PTS-{first}") };
        // As many as it is to have, should its last be missing.
        let filled = if stretch.count.is_some() { ",tpad=stop_mode=clone:stop_duration=1" } else { "" };
        ends + filled
    }

    /// All that is asked for of the pictures of `stretch` but the encoding:
    /// `[v]`.
    fn seen_graph(&self, of: &Source, inputs: &[Input], titles: &[Title], stretch: &Stretch) -> String {
        let from = stretch.pieces.iter().map(|p| {
            let k = Edit::input_at(inputs, middle(p));
            (format!("[{k}:v]{}", inputs[k].alike(of, of.rate)), inputs[k].begins)
        });
        let canvas = Canvas { of, since: 0.0, size: self.size(of), how: "lanczos", rate: self.rate, from: from.collect(), titles: (titles, inputs.len()) };
        let graph = self.put_together(&stretch.pieces, Some(canvas), false);
        graph + &format!(";[j]null{},format=yuv420p[v]", self.ends_in(stretch, self.length(), true))
    }

    /// What ffmpegs are told that hand the pictures of a copy to the one that
    /// makes it, one after the other; none if it reads the files itself.
    pub fn feeds(&self, of: &Source, from: &Path, titles: &[Title]) -> Vec<Vec<String>> {
        if of.is_sound() {
            return Vec::new();
        }
        let stretches = self.stretches(from, 0.0, &self.joined(), self.rate);
        if stretches.len() == 1 {
            return Vec::new();
        }
        let feed = |stretch: &Stretch| {
            let inputs = self.inputs(from, 0.0, &spans(&stretch.pieces));
            let mut args: Vec<String> = ["-nostdin", "-loglevel", "error"].map(String::from).into();
            args.extend(inputs.iter().flat_map(|i| i.one_of(true)));
            args.extend(titles.iter().flat_map(Title::arguments));
            args.extend(["-filter_complex_threads".into(), THREADS.into(), "-filter_complex".into(), self.seen_graph(of, &inputs, titles, stretch), "-map".into(), "[v]".into()]);
            args.extend(stretch.count.iter().flat_map(|n| ["-frames:v".into(), n.to_string()]));
            args.extend(["-f", "rawvideo", "-pix_fmt", "yuv420p", "pipe:1"].map(String::from));
            args
        };
        stretches.iter().map(feed).collect()
    }

    /// The same of the sound, if there is any: `[a]`. Its files are ffmpeg's
    /// inputs from `first` on, then come the songs.
    fn heard_graph(&self, of: &Source, inputs: &[Input], first: usize) -> String {
        let pieces = self.joined();
        let length = join::length(&pieces);
        let ends = self.ends("afade", length, true);
        let voices = match self.heard().is_empty() {
            true => String::new(),
            false => format!("{};{};", self.mixed(of, inputs, first), self.put_together(&pieces, None, true)),
        };
        if self.songs.is_empty() {
            return format!("{voices}[k]anull{ends}[a]");
        }
        voices.clone() + &self.with_songs(first + inputs.len(), (!voices.is_empty()).then_some("k"), length, &ends)
    }

    /// What ffmpeg reads for the sound of the edit by itself, and how that is
    /// put together: `[a]`.
    pub fn sound_alone(&self, of: &Source, from: &Path) -> (Vec<String>, String) {
        let inputs = self.inputs(from, 0.0, &spans(&self.joined()));
        let heard = if self.heard().is_empty() { &[][..] } else { &inputs[..] };
        let mut args: Vec<String> = heard.iter().flat_map(|i| i.one_of(false)).collect();
        args.extend(self.song_inputs(0.0));
        (args, self.heard_graph(of, heard, 0))
    }

    /// What ffmpeg is told to make `to` of `from`; `less` is a share of the
    /// rate, for another go at one that came out too large. On the GPU, or
    /// where that fails on the CPU. `titles` are its texts, drawn.
    pub fn arguments(&self, of: &Source, from: &Path, to: &Path, gpu: bool, less: f64, titles: &[Title]) -> Vec<String> {
        let mut args: Vec<String> = ["-nostdin", "-hide_banner", "-loglevel", "error", "-progress", "pipe:1", "-y"].map(String::from).into();
        if of.is_sound() {
            let (inputs, graph) = self.sound_alone(of, from);
            args.extend(inputs);
            args.extend(["-filter_complex", &graph, "-map", "[a]", "-c:a", "libmp3lame", "-b:a", &ALONE.to_string(), "-f", "mp3"].map(String::from));
            args.push(to.to_string_lossy().into());
            return args;
        }
        let bits = (self.bits(of) * less).max(LEAST_BITS) as u64;
        let inputs = self.inputs(from, 0.0, &spans(&self.joined()));
        let sound = self.sounds();
        let encoded = ["-c:a", "aac", "-b:a", "160k"].map(String::from);
        let file = ["-movflags", "+faststart", "-f", "mp4"].map(String::from);
        if self.keeps_pictures(of) {
            args.extend(inputs.iter().flat_map(Input::arguments));
            args.extend(self.song_inputs(0.0));
            // Only the sound is made anew: that takes no time to speak of.
            args.extend(["-map", "0:v:0", "-c:v", "copy"].map(String::from));
            if sound {
                let (voices, name) = if self.heard().is_empty() { (String::new(), None) } else { (self.mixed(of, &inputs, 0), Some("m")) };
                let (graph, out) = match self.songs.is_empty() {
                    true => (voices, "[m]"),
                    false => (format!("{voices}{}{}", if name.is_some() { ";" } else { "" }, self.with_songs(inputs.len(), name, of.length, "")), "[a]"),
                };
                args.extend(["-filter_complex".into(), graph, "-map".into(), out.into()]);
                args.extend(encoded);
            }
            args.extend(file);
            args.push(to.to_string_lossy().into());
            return args;
        }
        let heard = if self.heard().is_empty() { &[][..] } else { &inputs[..] };
        let stretches = self.stretches(from, 0.0, &self.joined(), self.rate);
        // Each file is read once for its pictures and once for its sound, in
        // graphs of their own. Read together, whatever sound is wanted early
        // brings its pictures along, to wait in memory by the hundred.
        let first = match &stretches[..] {
            [all] => {
                args.extend(inputs.iter().flat_map(|i| i.one_of(true)));
                args.extend(titles.iter().flat_map(Title::arguments));
                args.extend(["-filter_complex_threads".into(), THREADS.into(), "-filter_complex".into(), self.seen_graph(of, &inputs, titles, all)]);
                inputs.len() + titles.len()
            }
            // The pictures of all stretches come as one, see `feeds`.
            _ => {
                let (w, h) = self.size(of);
                args.extend(["-f", "rawvideo", "-pix_fmt", "yuv420p", "-video_size"].map(String::from));
                args.extend([format!("{w}x{h}"), "-framerate".into(), self.rate.to_string(), "-i".into(), "pipe:0".into()]);
                1
            }
        };
        args.extend(heard.iter().flat_map(|i| i.one_of(false)));
        args.extend(self.song_inputs(0.0));
        if sound {
            args.extend(["-filter_complex".into(), self.heard_graph(of, heard, first)]);
        }
        args.extend(["-map", if stretches.len() == 1 { "[v]" } else { "0:v" }].map(String::from));
        if sound {
            args.extend(["-map".into(), "[a]".into()]);
            args.extend(encoded);
        }
        let encoder: &[&str] = match gpu {
            true => &["-c:v", "h264_nvenc", "-preset", "p5", "-tune", "hq", "-multipass", "qres", "-rc", "vbr", "-spatial-aq", "1"],
            false => &["-c:v", "libx264", "-preset", "medium"],
        };
        args.extend(encoder.iter().map(|s| s.to_string()));
        args.extend(["-b:v".into(), bits.to_string(), "-maxrate".into(), (bits * 5 / 4).to_string(), "-bufsize".into(), (bits * 2).to_string()]);
        args.extend(file);
        args.push(to.to_string_lossy().into());
        args
    }

    /// The parts from `at` on, counted from there; the first begins at once.
    fn from(&self, at: f64) -> Vec<Piece> {
        let left = self.joined().into_iter().filter(|p| p.pace.to - at > 1e-3);
        let mut left: Vec<Piece> = left
            .map(|p| Piece { pace: Pace { from: (p.pace.from - at).max(0.0), to: p.pace.to - at, ..p.pace }, ..p })
            .collect();
        for n in 0..left.len() {
            // What is left of a part may be too short to fade over.
            left[n].over = match n {
                0 => 0.0,
                n => join::fitting(left[n].over, left[n - 1].lasts(), left[n].lasts()),
            };
        }
        left
    }

    /// Where in the clip a player is that began at `at` and has shown
    /// `shown` seconds; `None` past the end.
    pub fn place(&self, at: f64, shown: f64) -> Option<f64> {
        join::place(&self.from(at), shown).map(|t| at + t)
    }

    /// Whether a player that begins at `at` shows it from the beginning.
    fn whole(&self, at: f64) -> bool {
        self.next_kept(0.0).is_none_or(|first| at <= first + 1e-3)
    }

    /// What ffmpegs are told that play the edit from `at`, one after the
    /// other, and how many pictures each gives, if not all to the end: raw
    /// ones of `size`, `rate` a second. Pictures only.
    pub fn playing(&self, clip: &Path, of: &Source, at: f64, size: (u32, u32), rate: u32) -> Vec<(Vec<String>, Option<u64>)> {
        let pieces = self.from(at);
        let length = join::length(&pieces);
        let play = |stretch: &Stretch| {
            let pieces = &stretch.pieces;
            let inputs = self.inputs(clip, at, &spans(pieces));
            let of_input: Vec<usize> = pieces.iter().map(|p| Edit::input_at(&inputs, at + middle(p))).collect();
            let mut graph = String::new();
            for (k, input) in inputs.iter().enumerate() {
                let named: String = of_input.iter().enumerate().filter(|(_, i)| **i == k).map(|(n, _)| format!("[i{n}]")).collect();
                let alike = if self.shots.is_empty() { format!("fps={rate},") } else { input.alike(of, rate) };
                graph += &format!("[{k}:v]{alike}split={}{named};", of_input.iter().filter(|i| **i == k).count());
            }
            let from = of_input.iter().enumerate().map(|(n, k)| (format!("[i{n}]"), inputs[*k].begins - at)).collect();
            let put = self.put_together(pieces, Some(Canvas { of, since: at, size, how: "bilinear", rate, from, titles: (&[], 0) }), false);
            graph += &format!("{put};[j]null{}[v]", self.ends_in(stretch, length, self.whole(at)));
            let mut args: Vec<String> = ["-nostdin", "-loglevel", "error"].map(String::from).into();
            args.extend(inputs.iter().flat_map(|i| i.one_of(true)));
            args.extend(["-filter_complex_threads".into(), THREADS.into(), "-filter_complex".into(), graph, "-map".into(), "[v]".into()]);
            args.extend(stretch.count.iter().flat_map(|n| ["-frames:v".into(), n.to_string()]));
            args.extend(["-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"].map(String::from));
            (args, stretch.count)
        };
        self.stretches(clip, at, &pieces, rate).iter().map(play).collect()
    }

    /// What ffmpeg is told to play the sound of the edit from `at`: all
    /// `tracks` of what it is `of`, then the songs, side by side, two channels
    /// each, for whoever plays them to make each as loud as it is wanted at the
    /// moment.
    pub fn hearing(&self, of: &Source, clip: &Path, at: f64, tracks: usize) -> Vec<String> {
        let mut graph = String::new();
        let mut side = String::new();
        let pieces = self.from(at);
        let inputs = self.inputs(clip, at, &spans(&pieces));
        for k in 0..tracks {
            graph += &self.track(of, &inputs, 0, at, k, &format!("s{k}"));
            side += &format!("[s{k}]");
        }
        let merge = if tracks > 1 { format!("amerge=inputs={tracks}") } else { "anull".into() };
        if tracks > 0 {
            graph += &format!("{side}{merge}[m];{};", self.put_together(&pieces, None, true));
        }
        let left = join::length(&pieces);
        let (ends, now) = (self.ends("afade", left, self.whole(at)), self.course().shown(at));
        graph += &match self.songs.is_empty() {
            true => format!("[k]anull{ends}[a]"),
            false => self.beside_songs(inputs.len(), (tracks > 0).then_some("k"), now, left, &ends),
        };
        let mut args: Vec<String> = ["-nostdin", "-loglevel", "error"].map(String::from).into();
        args.extend(inputs.iter().flat_map(|i| i.one_of(false)));
        args.extend(self.song_inputs(now));
        args.extend(["-filter_complex".into(), graph]);
        args.extend(["-map", "[a]", "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1"].map(String::from));
        args
    }

    /// The most the file may take, if one was asked for.
    pub fn most(&self) -> Option<u64> {
        match self.quality {
            Quality::Megabytes(m) => Some(m as u64 * 1_000_000),
            _ => None,
        }
    }
}

/// From where to where each is.
fn spans(pieces: &[Piece]) -> Vec<(f64, f64)> {
    pieces.iter().map(|p| (p.pace.from, p.pace.to)).collect()
}

fn middle(piece: &Piece) -> f64 {
    (piece.pace.from + piece.pace.to) / 2.0
}

/// The sound's part of a speed: each step of ffmpeg's filter does 0.5 to 2.
fn tempo(speed: f64) -> String {
    let mut left = speed;
    let mut steps = String::new();
    while !(0.5..=2.0).contains(&left) {
        let step = if left > 2.0 { 2.0 } else { 0.5 };
        steps += &format!(",atempo={step}");
        left /= step;
    }
    if left != 1.0 {
        steps += &format!(",atempo={left}");
    }
    steps
}

/// A name for what is made: the clip's, and what was done to it.
pub fn name(clip: &str, edit: &Edit, of: &Source) -> String {
    let mut name = clip.to_string();
    if !edit.shots.is_empty() {
        name += " joined";
    }
    if edit.frame.shape != 0 {
        name += &format!(" {}", SHAPES[edit.frame.shape as usize % SHAPES.len()].0.replace(':', "x"));
    }
    if let Some(h) = edit.height {
        name += &format!(" {h}p");
    }
    if edit.speed != 1.0 {
        name += &format!(" {}x", edit.speed);
    }
    match edit.quality {
        Quality::Best => {}
        Quality::Megabits(m) => name += &format!(" {m}Mbit"),
        Quality::Megabytes(m) => name += &format!(" {m}MB"),
    }
    if (edit.start, edit.end) != (0.0, of.length) || edit.cuts.iter().any(|c| !c.is_split()) {
        name += " cut";
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    const OF: Source = Source { length: 30.0, w: 2560, h: 1600, tracks: Vec::new(), all: false, mixed: false, plain: false, rate: 60, bytes: 225_000_000 };

    fn of() -> Source {
        OF
    }

    /// With a game's sound, a chat's and music.
    fn heard() -> Source {
        Source { tracks: ["A game", "Discord", "Spotify"].map(String::from).into(), plain: true, ..of() }
    }

    #[test]
    fn a_clip_is_shared_with_the_game_s_sound_alone_unless_more_is_asked_for() {
        let of = heard();
        let mut edit = Edit::none(&of);
        // The file has the others in it, so it never goes out as it is.
        assert!(edit.is_none(&of) && !edit.is_the_file(&of));
        let args = |edit: &Edit| edit.arguments(&of, Path::new("a"), Path::new("b"), true, 1.0, &[]).join(" ");
        assert!(args(&edit).contains("[0:a:0]") && !args(&edit).contains("[0:a:1]"));
        assert!(args(&edit).contains("-c:v copy"));
        edit.voices[2] = Voice { volume: 40, ..Voice::default() };
        assert!(args(&edit).contains("[0:a:2]volume=0.40") && !args(&edit).contains("[0:a:1]"));
        edit.speed = 2.0;
        // Read once more, for its sound alone.
        assert!(args(&edit).contains("-vn -i a") && args(&edit).contains("[1:a:2]") && !args(&edit).contains("-c:v copy"));
    }

    #[test]
    fn a_part_has_a_speed_of_its_own() {
        let mut edit = Edit::none(&OF);
        edit.pace(10.0, 12.0, 0.5);
        edit.cut(20.0, 25.0);
        assert!((edit.length() - 27.0).abs() < 1e-9);
        // Ten seconds, then the slow part, then on.
        assert_eq!([0.0, 11.0, 13.9, 15.0].map(|s| (edit.place(0.0, s).unwrap() * 100.0).round() / 100.0), [0.0, 10.5, 11.95, 13.0]);
        assert_eq!(edit.place(11.0, 1.0), Some(11.5));
        // Over the half of it, another speed; as fast as the rest, none.
        edit.pace(11.0, 14.0, 2.0);
        assert_eq!(edit.paces.iter().map(|p| (p.from, p.to, p.speed)).collect::<Vec<_>>(), [(10.0, 11.0, 0.5), (11.0, 14.0, 2.0)]);
        edit.pace(0.0, 30.0, 1.0);
        assert_eq!(edit.paces, []);
        edit.pace(3.0, 3.01, 4.0);
        assert_eq!(edit.paces, [], "too little of it");
    }

    #[test]
    fn with_every_voice_off_the_copy_has_no_sound() {
        let of = heard();
        let mut edit = Edit::none(&of);
        edit.voices.iter_mut().for_each(|v| v.on = false);
        for speed in [1.0, 2.0] {
            edit.speed = speed;
            let args = edit.arguments(&of, Path::new("a"), Path::new("b"), true, 1.0, &[]).join(" ");
            assert!(!args.contains("0:a") && !args.contains("aac"), "{args}");
        }
    }

    #[test]
    fn untouched_it_is_the_clip_itself() {
        let edit = Edit::none(&OF);
        assert!(edit.is_the_file(&OF));
        assert!(edit.is_none(&OF));
        assert_eq!((edit.length(), edit.bytes(&OF)), (30.0, OF.bytes));
        assert_eq!(name("a", &edit, &OF), "a");
    }

    #[test]
    fn cuts_leave_the_rest_in_order_and_touching_ones_join() {
        let mut edit = Edit::none(&OF);
        assert!(edit.cut(10.0, 5.0));
        assert!(edit.cut(20.0, 22.0));
        assert_eq!(edit.kept(), [(0.0, 5.0), (10.0, 20.0), (22.0, 30.0)]);
        assert!(edit.cut(8.0, 21.0));
        assert!(matches!(edit.cuts[..], [Cut { from: 5.0, to: 22.0, .. }]), "{:?}", edit.cuts);
        edit.set_start(6.0);
        edit.set_end(25.0, &OF);
        assert_eq!(edit.kept(), [(22.0, 25.0)]);
        assert_eq!(edit.next_kept(3.0), Some(22.0));
        assert_eq!(edit.next_kept(25.0), None);
    }

    #[test]
    fn a_split_makes_two_parts_and_the_same_copy() {
        let mut edit = Edit::none(&OF);
        assert!(edit.split(10.0) && edit.split(20.0));
        assert_eq!((edit.piece(5.0), edit.piece(10.0), edit.piece(29.0)), (Some((0.0, 10.0)), Some((10.0, 20.0)), Some((20.0, 30.0))));
        // Nothing is asked for yet, so the clip itself will do.
        assert!(edit.is_the_file(&OF) && !edit.is_none(&OF) && edit.asked() == Edit::none(&OF));
        assert_eq!((edit.kept(), edit.length()), (vec![(0.0, 30.0)], 30.0));
        assert_eq!(edit.split_at(20.001), Some(1));
        // One part taken out leaves the others as they were.
        assert!(edit.cut(10.0, 20.0));
        assert_eq!(edit.kept(), [(0.0, 10.0), (20.0, 30.0)]);
        assert_eq!((edit.cuts.len(), edit.piece(15.0)), (1, None));
    }

    #[test]
    fn two_parts_can_fade_into_each_other_where_nothing_was_cut() {
        let mut edit = Edit::none(&OF);
        edit.split(10.0);
        edit.cuts[0].way = Way::Fade;
        assert!(!edit.is_the_file(&OF));
        assert!((edit.length() - 29.5).abs() < 1e-9);
        assert!(edit.arguments(&OF, Path::new("a.mp4"), Path::new("b.mp4"), true, 1.0, &[]).join(" ").contains("xfade=transition=fade:duration=0.500:offset=9.500"));
        // Cut into from there, it still does.
        edit.cut(10.0, 12.0);
        assert!(matches!(edit.cuts[..], [Cut { from: 10.0, to: 12.0, way: Way::Fade, .. }]), "{:?}", edit.cuts);
    }

    #[test]
    fn rejects_a_split_at_an_edge_or_where_nothing_is_kept() {
        let mut edit = Edit::none(&OF);
        edit.set_start(5.0);
        edit.cut(10.0, 12.0);
        assert!([0.0, 3.0, 5.0, 10.0, 11.0, 12.0, 30.0, 31.0].into_iter().all(|at| !edit.split(at)));
        assert!(edit.split(20.0) && !edit.split(20.0));
        assert_eq!(edit.edges(), [5.0, 10.0, 12.0, 20.0, 30.0]);
    }

    #[test]
    fn rejects_a_cut_of_nothing_and_one_of_everything() {
        let mut edit = Edit::none(&OF);
        assert!(!edit.cut(4.0, 4.01));
        assert!(!edit.cut(-5.0, 99.0));
        assert_eq!(edit, Edit::none(&OF));
    }

    #[test]
    fn the_ends_never_cross_or_leave_the_clip() {
        let mut edit = Edit::none(&OF);
        edit.set_start(99.0);
        assert!(edit.length() >= LEAST - 1e-9);
        edit.set_start(-3.0);
        edit.set_end(-3.0, &OF);
        assert!(edit.start == 0.0 && edit.end >= LEAST);
        edit.set_end(99.0, &OF);
        assert_eq!(edit.end, 30.0);
    }

    #[test]
    fn a_player_knows_where_it_is_over_cuts_and_at_any_speed() {
        let mut edit = Edit::none(&OF);
        edit.cut(5.0, 10.0);
        edit.speed = 2.0;
        assert_eq!(edit.place(0.0, 1.0), Some(2.0));
        assert_eq!(edit.place(0.0, 3.0), Some(11.0));
        assert_eq!(edit.place(6.0, 0.0), Some(10.0));
        assert_eq!(edit.place(0.0, 12.5), None);
    }

    #[test]
    fn slow_motion_lasts_longer_and_a_wanted_size_still_holds() {
        let mut edit = Edit::none(&OF);
        edit.quality = Quality::Megabytes(50);
        for speed in SPEEDS {
            edit.speed = speed;
            assert_eq!(edit.length(), 30.0 / speed);
            assert!(edit.bytes(&OF) <= 50_000_000, "{speed}: {}", edit.bytes(&OF));
        }
    }

    #[test]
    fn a_wanted_size_larger_than_the_clip_wastes_nothing() {
        let mut edit = Edit::none(&OF);
        edit.quality = Quality::Megabytes(5000);
        assert!(edit.bytes(&OF) <= OF.bytes);
    }

    #[test]
    fn sound_is_kept_in_step_at_every_speed() {
        for speed in SPEEDS {
            let all: f64 = tempo(speed).split(",atempo=").skip(1).map(|s| s.parse::<f64>().unwrap()).inspect(|s| assert!((0.5..=2.0).contains(s))).product();
            assert!((all - speed).abs() < 1e-9, "{speed}");
        }
    }
}
