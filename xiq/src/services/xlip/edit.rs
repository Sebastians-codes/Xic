//! What is to be made of a clip: the parts kept, how fast, how large. Pure:
//! an edit in, ffmpeg's arguments out. The original is only ever read.

use std::path::Path;

use super::voice::Voice;

/// Heights a copy can have; those not below the clip's own are left out.
pub const HEIGHTS: [u32; 3] = [1440, 1080, 720];
pub const SPEEDS: [f64; 7] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];
pub const RATES: [u32; 3] = [24, 30, 60];
/// Shorter is no clip.
pub const LEAST: f64 = 0.1;
/// Bits a second for the sound, where there is any.
const SOUND: f64 = 160_000.0;
/// Of a wanted size, what the pictures may take: the rest is the file's own
/// and what an encoder misses by.
const SHARE: f64 = 0.94;
const LEAST_BITS: f64 = 100_000.0;

/// A clip as it was saved.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Source {
    pub length: f64,
    pub w: u32,
    pub h: u32,
    /// Whose sound each of its tracks is, the game's first.
    pub tracks: Vec<String>,
    /// They are as they were recorded, which not every program plays.
    pub plain: bool,
    pub bytes: u64,
}

/// Adds the part `a` to `b`; parts that touch become one.
fn join(parts: &mut Vec<(f64, f64)>, mut a: f64, mut b: f64) {
    let mut joined = Vec::new();
    for &(x, y) in parts.iter() {
        if y < a || x > b {
            joined.push((x, y));
        } else {
            (a, b) = (a.min(x), b.max(y));
        }
    }
    joined.push((a, b));
    joined.sort_by(|p, q| p.0.total_cmp(&q.0));
    *parts = joined;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Quality {
    /// As good as the clip is.
    Best,
    Megabits(u32),
    /// The file no larger than this many MB.
    Megabytes(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Edit {
    pub start: f64,
    pub end: f64,
    /// Parts left out, in order and apart.
    pub cuts: Vec<(f64, f64)>,
    pub speed: f64,
    /// `None`: the clip's own.
    pub height: Option<u32>,
    pub rate: u32,
    pub quality: Quality,
    /// For each of the clip's tracks.
    pub voices: Vec<Voice>,
}

impl Edit {
    /// With the first track alone: the others may be of people who do not
    /// know that they are in a clip.
    pub fn none(of: &Source) -> Self {
        let voices = (0..of.tracks.len()).map(|k| Voice { on: k == 0, ..Voice::default() }).collect();
        Edit { start: 0.0, end: of.length, cuts: Vec::new(), speed: 1.0, height: None, rate: 60, quality: Quality::Best, voices }
    }

    /// The clip's file will do as it is: nothing is asked for, and all in it
    /// can be played anywhere and is meant to be heard.
    pub fn is_the_file(&self, of: &Source) -> bool {
        self.is_none(of) && of.tracks.len() <= 1 && !of.plain
    }

    /// The pictures are the clip's own.
    fn keeps_pictures(&self, of: &Source) -> bool {
        Edit { voices: Vec::new(), ..self.clone() } == Edit { voices: Vec::new(), ..Edit::none(of) }
    }

    /// The tracks to be heard, and how loud.
    fn heard(&self) -> Vec<(usize, &Voice)> {
        self.voices.iter().enumerate().filter(|(_, v)| v.on && v.volume > 0).collect()
    }

    /// Bits a second the sound takes.
    fn sound(&self) -> f64 {
        if self.heard().is_empty() { 0.0 } else { SOUND }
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
        join(&mut self.cuts, a, b);
        if self.kept().is_empty() {
            self.cuts = before;
            return false;
        }
        true
    }

    /// The parts kept, in order.
    pub fn kept(&self) -> Vec<(f64, f64)> {
        let mut at = self.start;
        let mut kept = Vec::new();
        for &(a, b) in self.cuts.iter().chain([&(self.end, self.end)]) {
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
        self.kept().iter().map(|k| k.1 - k.0).sum::<f64>() / self.speed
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
                let h = self.height.unwrap_or(of.h).min(of.h) as f64;
                own * (h / of.h.max(1) as f64).powi(2)
            }
        }
    }

    /// About how large the file gets.
    pub fn bytes(&self, of: &Source) -> u64 {
        if self.keeps_pictures(of) {
            return of.bytes;
        }
        ((self.bits(of) + self.sound()) * self.length() / 8.0) as u64
    }

    /// The voices wanted as one sound, `[m]`.
    fn mixed(&self, of: &Source) -> String {
        let heard = self.heard();
        let mut graph = String::new();
        let mut together = String::new();
        for (n, (k, voice)) in heard.iter().enumerate() {
            graph += &format!("[0:a:{k}]{}[s{n}];", voice.filter(of.length));
            together += &format!("[s{n}]");
        }
        // Too loud together, they are held back rather than cut off.
        graph + &format!("{together}amix=inputs={}:normalize=0:duration=longest,alimiter=limit=0.97:level=0[m]", heard.len())
    }

    /// The parts put together, faster or slower, at the size and rate asked.
    fn filter(&self, of: &Source) -> String {
        let kept = self.kept();
        let sound = !self.heard().is_empty();
        let mut graph = String::new();
        let mut joined = String::new();
        if sound {
            let parts: String = (0..kept.len()).map(|i| format!("[m{i}]")).collect();
            graph = format!("{};[m]asplit={}{parts};", self.mixed(of), kept.len());
        }
        for (i, (a, b)) in kept.iter().enumerate() {
            graph += &format!("[0:v]trim={a:.3}:{b:.3},setpts=(PTS-STARTPTS)/{}[v{i}];", self.speed);
            joined += &format!("[v{i}]");
            if sound {
                graph += &format!("[m{i}]atrim={a:.3}:{b:.3},asetpts=PTS-STARTPTS{}[a{i}];", tempo(self.speed));
                joined += &format!("[a{i}]");
            }
        }
        let (sound, out) = if sound { (1, "[a]") } else { (0, "") };
        graph += &format!("{joined}concat=n={}:v=1:a={sound}[j]{out};[j]fps={}", kept.len(), self.rate);
        if let Some(h) = self.height.filter(|&h| h < of.h) {
            // Even, and in the clip's own shape.
            graph += &format!(",scale=-2:{h}:flags=lanczos");
        }
        graph + ",format=yuv420p[v]"
    }

    /// What ffmpeg is told to make `to` of `from`; `less` is a share of the
    /// rate, for another go at one that came out too large. On the GPU, or
    /// where that fails on the CPU.
    pub fn arguments(&self, of: &Source, from: &Path, to: &Path, gpu: bool, less: f64) -> Vec<String> {
        let bits = (self.bits(of) * less).max(LEAST_BITS) as u64;
        let mut args: Vec<String> = ["-nostdin", "-hide_banner", "-loglevel", "error", "-progress", "pipe:1", "-y", "-i"].map(String::from).into();
        args.push(from.to_string_lossy().into());
        let sound = !self.heard().is_empty();
        let encoded = ["-c:a", "aac", "-b:a", "160k"].map(String::from);
        let file = ["-movflags", "+faststart", "-f", "mp4"].map(String::from);
        if self.keeps_pictures(of) {
            // Only the sound is made anew: that takes no time to speak of.
            args.extend(["-map", "0:v:0", "-c:v", "copy"].map(String::from));
            if sound {
                args.extend(["-filter_complex".into(), self.mixed(of), "-map".into(), "[m]".into()]);
                args.extend(encoded);
            }
            args.extend(file);
            args.push(to.to_string_lossy().into());
            return args;
        }
        args.extend(["-filter_complex".into(), self.filter(of), "-map".into(), "[v]".into()]);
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

    /// The kept parts from `at` on, counted from there.
    fn from(&self, at: f64) -> Vec<(f64, f64)> {
        let left = self.kept().into_iter().filter(|k| k.1 - at > 1e-3);
        left.map(|k| ((k.0 - at).max(0.0), k.1 - at)).collect()
    }

    /// Where in the clip a player is that began at `at` and has shown
    /// `shown` seconds; `None` past the end.
    pub fn place(&self, at: f64, shown: f64) -> Option<f64> {
        let mut left = shown * self.speed;
        for (a, b) in self.from(at) {
            if left < b - a {
                return Some(at + a + left);
            }
            left -= b - a;
        }
        None
    }

    /// What ffmpeg is told to play the edit from `at`: raw pictures of `size`,
    /// `rate` a second. Pictures only.
    pub fn playing(&self, clip: &Path, at: f64, size: (u32, u32), rate: u32) -> Vec<String> {
        let mut graph = String::new();
        let mut joined = String::new();
        let parts = self.from(at);
        for (i, (a, b)) in parts.iter().enumerate() {
            graph += &format!("[0:v]trim={a:.3}:{b:.3},setpts=(PTS-STARTPTS)/{}[v{i}];", self.speed);
            joined += &format!("[v{i}]");
        }
        let (w, h) = size;
        graph += &format!("{joined}concat=n={}:v=1:a=0,fps={rate},scale={w}:{h}:flags=bilinear[v]", parts.len());
        let mut args: Vec<String> = ["-nostdin", "-loglevel", "error", "-ss"].map(String::from).into();
        args.extend([format!("{at:.3}"), "-i".into(), clip.to_string_lossy().into(), "-filter_complex".into(), graph]);
        args.extend(["-map", "[v]", "-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"].map(String::from));
        args
    }

    /// What ffmpeg is told to play the sound of the edit from `at`: all
    /// `tracks` side by side, two channels each, for whoever plays them to
    /// make each as loud as it is wanted at the moment.
    pub fn hearing(&self, clip: &Path, at: f64, tracks: usize) -> Vec<String> {
        let mut graph = String::new();
        let mut side = String::new();
        for k in 0..tracks {
            graph += &format!("[0:a:{k}]aresample=48000,aformat=channel_layouts=stereo[s{k}];");
            side += &format!("[s{k}]");
        }
        let parts = self.from(at);
        let names: String = (0..parts.len()).map(|i| format!("[m{i}]")).collect();
        let merge = if tracks > 1 { format!("amerge=inputs={tracks}") } else { "anull".into() };
        graph += &format!("{side}{merge},asplit={}{names};", parts.len());
        let mut joined = String::new();
        for (i, (a, b)) in parts.iter().enumerate() {
            graph += &format!("[m{i}]atrim={a:.3}:{b:.3},asetpts=PTS-STARTPTS{}[a{i}];", tempo(self.speed));
            joined += &format!("[a{i}]");
        }
        graph += &format!("{joined}concat=n={}:v=0:a=1[a]", parts.len());
        let mut args: Vec<String> = ["-nostdin", "-loglevel", "error", "-ss"].map(String::from).into();
        args.extend([format!("{at:.3}"), "-i".into(), clip.to_string_lossy().into(), "-filter_complex".into(), graph]);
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
    if (edit.start, edit.end) != (0.0, of.length) || !edit.cuts.is_empty() {
        name += " cut";
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    const OF: Source = Source { length: 30.0, w: 2560, h: 1600, tracks: Vec::new(), plain: false, bytes: 225_000_000 };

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
        let args = |edit: &Edit| edit.arguments(&of, Path::new("a"), Path::new("b"), true, 1.0).join(" ");
        assert!(args(&edit).contains("[0:a:0]") && !args(&edit).contains("[0:a:1]"));
        assert!(args(&edit).contains("-c:v copy"));
        edit.voices[2] = Voice { volume: 40, ..Voice::default() };
        assert!(args(&edit).contains("[0:a:2]volume=0.40") && !args(&edit).contains("[0:a:1]"));
        edit.speed = 2.0;
        assert!(args(&edit).contains("[0:a:2]") && !args(&edit).contains("-c:v copy"));
    }

    #[test]
    fn with_every_voice_off_the_copy_has_no_sound() {
        let of = heard();
        let mut edit = Edit::none(&of);
        edit.voices.iter_mut().for_each(|v| v.on = false);
        for speed in [1.0, 2.0] {
            edit.speed = speed;
            let args = edit.arguments(&of, Path::new("a"), Path::new("b"), true, 1.0).join(" ");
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
        assert_eq!(edit.cuts, [(5.0, 22.0)]);
        edit.set_start(6.0);
        edit.set_end(25.0, &OF);
        assert_eq!(edit.kept(), [(22.0, 25.0)]);
        assert_eq!(edit.next_kept(3.0), Some(22.0));
        assert_eq!(edit.next_kept(25.0), None);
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
