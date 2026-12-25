//! A clip put together of parts of several, itself among them. All that is
//! done to it is in the time of the whole; this says which file a moment of
//! that is from. Parts are put somewhere else by putting the whole together
//! anew, with what was done to each going with it. Pure.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::edit::{join, Cut, Edit, Pace, Source, LEAST};
use super::frame::Zoom;
use super::join::Way;
use super::title::Text;
use super::voice::{Part, Voice};

/// No more: each is a file ffmpeg reads and holds pictures of, about 80 MB.
pub const MOST: usize = 12;
/// What is this near to something is there.
const NEAR: f64 = 0.008;

/// A part of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Shot {
    pub path: PathBuf,
    pub of: Arc<Source>,
    /// In seconds of that file.
    pub from: f64,
    pub to: f64,
    /// Which of the whole's tracks each of the file's own is.
    pub lanes: Vec<usize>,
}

impl Shot {
    pub fn lasts(&self) -> f64 {
        self.to - self.from
    }

    fn whole(path: &Path, of: &Source, lanes: Vec<usize>) -> Self {
        Shot { path: path.into(), of: Arc::new(of.clone()), from: 0.0, to: of.length, lanes }
    }
}

/// Something that lasts from one moment to another.
trait Lasts: Clone + PartialEq {
    fn span(&self) -> (f64, f64);
    fn at(&self, from: f64, to: f64) -> Self;
}

macro_rules! lasts {
    ($($of:ty),*) => {$(
        impl Lasts for $of {
            fn span(&self) -> (f64, f64) {
                (self.from, self.to)
            }
            fn at(&self, from: f64, to: f64) -> Self {
                Self { from, to, ..self.clone() }
            }
        }
    )*};
}
lasts!(Cut, Pace, Zoom, Part, Text);

/// `all` as they are once the whole is these `parts` of what it was: what is
/// in two of them is there twice, what is over two that part is in two, and
/// what comes together again is one.
fn moved<T: Lasts>(all: &[T], parts: &[(f64, f64)]) -> Vec<T> {
    let mut now: Vec<T> = Vec::new();
    for one in all {
        let (from, to) = one.span();
        let mut start = 0.0;
        for &(a, b) in parts {
            let (x, y) = (from.max(a), to.min(b));
            if y - x > NEAR {
                now.push(one.at(start + x - a, start + y - a));
            }
            start += b - a;
        }
    }
    now.sort_by(|p, q| p.span().0.total_cmp(&q.span().0));
    now.dedup_by(|next, last| {
        let ((from, to), (start, end)) = (last.span(), next.span());
        let one = (start - to).abs() < 1e-6 && last.at(start, end) == *next;
        if one {
            *last = last.at(from, end);
        }
        one
    });
    now
}

impl Edit {
    /// What it is all together: the clip itself, which is `own`, or that with
    /// the others.
    pub fn together(&self, own: &Source) -> Source {
        if self.shots.is_empty() {
            return own.clone();
        }
        let share = |s: &Shot| s.of.bytes as f64 * s.lasts() / s.of.length.max(LEAST);
        Source {
            length: self.shots.iter().map(Shot::lasts).sum(),
            tracks: self.tracks(),
            plain: true,
            bytes: self.shots.iter().map(share).sum::<f64>() as u64,
            ..own.clone()
        }
    }

    /// Whose sound each track of the whole is.
    fn tracks(&self) -> Vec<String> {
        let all = self.shots.iter().flat_map(|s| s.lanes.iter().zip(&s.of.tracks));
        let count = self.shots.iter().flat_map(|s| &s.lanes).max().map_or(0, |k| k + 1);
        (0..count).map(|k| all.clone().find(|l| *l.0 == k).map_or(String::new(), |l| l.1.clone())).collect()
    }

    /// Where one file gives way to the next.
    pub fn seams(&self) -> Vec<f64> {
        let ends = self.shots.iter().scan(0.0, |at, s| {
            *at += s.lasts();
            Some(*at)
        });
        ends.take(self.shots.len().saturating_sub(1)).collect()
    }

    /// The shot that is seen at `at`, and where in the whole it begins.
    pub fn shot(&self, at: f64) -> Option<(&Shot, f64)> {
        let mut start = 0.0;
        for (k, shot) in self.shots.iter().enumerate() {
            if at < start + shot.lasts() || k + 1 == self.shots.len() {
                return Some((shot, start));
            }
            start += shot.lasts();
        }
        None
    }

    /// Whether another part of a file fits.
    pub fn has_room(&self, for_more: usize) -> bool {
        self.shots.len().max(1) + for_more <= MOST
    }

    /// Puts the file at `new` after the rest of this clip, which is at `clip`
    /// and `own` by itself.
    pub fn append(&mut self, (clip, own): (&Path, &Source), new: &Path, of: &Source) -> bool {
        if !self.has_room(1) || of.length < LEAST {
            return false;
        }
        self.begin(clip, own);
        let was = self.together(own).length;
        if was - self.end > 1e-6 {
            // What was left out at the end stays so.
            join(&mut self.cuts, Cut { from: self.end, to: was, way: Way::Cut, takes: 5 });
        }
        let names = self.tracks();
        let mut lanes: Vec<usize> = Vec::new();
        for (k, name) in of.tracks.iter().enumerate() {
            // A game's sound is a game's sound; the others go by who it is.
            let same = (1..names.len()).find(|n| names[*n] == *name && !lanes.contains(n));
            let next = names.len().max(lanes.iter().max().map_or(0, |l| l + 1));
            let lane = if k == 0 { 0 } else { same.unwrap_or(next.max(1)) };
            lanes.push(lane);
            while self.voices.len() <= lane {
                self.voices.push(Voice { on: self.voices.is_empty() || of.all, ..Voice::default() });
            }
        }
        self.shots.push(Shot::whole(new, of, lanes));
        self.end = was + of.length;
        self.settle(clip);
        self.refit_songs(was, was + of.length);
        true
    }

    fn begin(&mut self, clip: &Path, own: &Source) {
        if self.shots.is_empty() {
            self.shots = vec![Shot::whole(clip, own, (0..own.tracks.len()).collect())];
        }
    }

    /// The parts that are kept, from edge to edge.
    pub fn parts(&self) -> Vec<(f64, f64)> {
        let edges = self.edges();
        edges.windows(2).filter_map(|e| self.piece((e[0] + e[1]) / 2.0)).collect()
    }

    /// The part that what is from `a` to `b` would change places with.
    pub fn beside(&self, (a, b): (f64, f64), later: bool) -> Option<(f64, f64)> {
        // (What it is out of the middle of is a part before it, and one after.)
        let mut apart = self.clone();
        for at in [a, b] {
            apart.split(at);
        }
        let parts = apart.parts();
        match later {
            true => parts.into_iter().find(|p| p.0 >= b - NEAR),
            false => parts.into_iter().rfind(|p| p.1 <= a + NEAR),
        }
    }

    /// The clip put together anew of these parts of it, in order.
    fn rebuild(&mut self, parts: &[(f64, f64)]) {
        let mut shots: Vec<Shot> = Vec::new();
        for &(a, b) in parts {
            let mut start = 0.0;
            for shot in &self.shots {
                let (x, y) = (a.max(start), b.min(start + shot.lasts()));
                if y - x > 1e-6 {
                    shots.push(Shot { from: shot.from + x - start, to: shot.from + y - start, ..shot.clone() });
                }
                start += shot.lasts();
            }
        }
        self.shots = shots;
        let splits: Vec<Cut> = self.cuts.iter().filter(|c| c.is_split()).copied().collect();
        let cuts: Vec<Cut> = self.cuts.iter().filter(|c| !c.is_split()).copied().collect();
        self.cuts = Vec::new();
        for cut in moved(&cuts, parts) {
            join(&mut self.cuts, cut);
        }
        // One between two parts is for whoever moves them to say.
        let mut start = 0.0;
        for &(a, b) in parts {
            for split in splits.iter().filter(|c| c.from > a + NEAR && c.from < b - NEAR) {
                self.meet(start + split.from - a, *split);
            }
            start += b - a;
        }
        self.paces = moved(&self.paces, parts);
        self.zooms = moved(&self.zooms, parts);
        self.texts = moved(&self.texts, parts);
        for voice in &mut self.voices {
            voice.parts = moved(&voice.parts, parts);
        }
    }

    /// Two parts meet at `at`, as they do at `how`, if nothing is cut there.
    fn meet(&mut self, at: f64, how: Cut) {
        if !self.cuts.iter().any(|c| c.from - NEAR <= at && at <= c.to + NEAR) {
            self.cuts.push(Cut { from: at, to: at, ..how });
            self.cuts.sort_by(|p, q| p.from.total_cmp(&q.from));
        }
    }

    /// Files that go on where they were left are one again, and no longer any
    /// if that is all of the clip itself; where others meet can be seen.
    fn settle(&mut self, clip: &Path) {
        let mut shots: Vec<Shot> = Vec::new();
        for shot in self.shots.drain(..) {
            match shots.last_mut() {
                Some(last) if last.path == shot.path && (last.to - shot.from).abs() < 1e-6 => last.to = shot.to,
                _ => shots.push(shot),
            }
        }
        if let [one] = shots.as_slice() {
            if one.path == clip && one.lasts() > one.of.length - 1e-6 {
                self.voices.truncate(one.of.tracks.len());
                shots.clear();
            }
        }
        self.shots = shots;
        for seam in self.seams() {
            self.meet(seam, Cut { from: seam, to: seam, way: Way::Cut, takes: 5 });
        }
    }

    /// How it is at `at`, where one part follows another at once.
    fn way_at(&self, at: f64) -> Option<Cut> {
        self.split_at(at).map(|k| self.cuts[k])
    }

    /// What is from `a` to `b` changes places with the part before it, or
    /// after it. Returns where it is then.
    pub fn swap(&mut self, (clip, own): (&Path, &Source), (a, b): (f64, f64), later: bool) -> Option<(f64, f64)> {
        let other = self.beside((a, b), later)?;
        let (first, second) = if later { ((a, b), other) } else { (other, (a, b)) };
        let mut new = self.clone();
        new.begin(clip, own);
        let length = new.together(own).length;
        // How parts give way to each other there stays as it is.
        let ways = [first.0, first.1, second.1].map(|at| self.way_at(at));
        let between = second.0 - first.1;
        new.rebuild(&[(0.0, first.0), second, (first.1, second.0), first, (second.1, length)]);
        let middle = first.0 + second.1 - second.0;
        for (at, way) in [first.0, middle, second.1].into_iter().zip(ways) {
            if let Some(way) = way {
                new.meet(at, way);
            }
        }
        new.settle(clip);
        if new.shots.len() > MOST {
            return None;
        }
        *self = new;
        let lasts = b - a;
        Some(if later { (middle + between, middle + between + lasts) } else { (first.0, first.0 + lasts) })
    }

    /// What is from `a` to `b` comes once more after itself. Returns where.
    pub fn twice(&mut self, (clip, own): (&Path, &Source), (a, b): (f64, f64)) -> Option<(f64, f64)> {
        let mut new = self.clone();
        new.begin(clip, own);
        let length = new.together(own).length;
        new.rebuild(&[(0.0, b), (a, b), (b, length)]);
        if let Some(way) = self.way_at(b) {
            new.meet(b + b - a, way);
        }
        // Even where the file goes on by itself.
        new.meet(b, Cut { from: b, to: b, way: Way::Cut, takes: 5 });
        new.end = self.end + b - a;
        new.settle(clip);
        new.refit_songs(length, length + b - a);
        if new.shots.len() > MOST {
            return None;
        }
        *self = new;
        Some((b, b + b - a))
    }

    /// Without the files that are `gone`; true if there were any.
    pub fn without(&mut self, clip: &Path, gone: impl Fn(&Path) -> bool) -> bool {
        let mut start = 0.0;
        let mut parts = Vec::new();
        for shot in &self.shots {
            if !gone(&shot.path) {
                parts.push((start, start + shot.lasts()));
            }
            start += shot.lasts();
        }
        if parts.len() == self.shots.len() {
            return false;
        }
        let left = |at: f64| parts.iter().map(|p| (at.min(p.1) - p.0).max(0.0)).sum::<f64>();
        let (from, to, all) = (left(self.start), left(self.end), left(start));
        self.rebuild(&parts);
        (self.start, self.end) = if to - from < LEAST { (0.0, all) } else { (from, to) };
        // Tracks nothing is on any more.
        let used = |k: &usize| self.shots.iter().any(|s| s.lanes.contains(k));
        let lanes: Vec<usize> = (0..self.voices.len()).filter(used).collect();
        self.voices = lanes.iter().map(|k| self.voices[*k].clone()).collect();
        for lane in self.shots.iter_mut().flat_map(|s| &mut s.lanes) {
            *lane = lanes.iter().position(|k| k == lane).unwrap_or(0);
        }
        self.settle(clip);
        self.refit_songs(start, all);
        true
    }

    /// A file it is made of has another name now.
    pub fn renamed(&mut self, from: &Path, to: &Path) {
        for shot in self.shots.iter_mut().filter(|s| s.path == from) {
            shot.path = to.into();
        }
    }

    /// How many files there are beside the clip itself.
    pub fn others(&self, clip: &Path) -> usize {
        let mut all: Vec<&Path> = self.shots.iter().map(|s| s.path.as_path()).filter(|p| *p != clip).collect();
        all.sort();
        all.dedup();
        all.len()
    }
}

/// A file as ffmpeg reads it.
pub struct Input<'a> {
    path: &'a Path,
    /// From there on, and only for so long where it is not all of the clip.
    skip: f64,
    lasts: Option<f64>,
    /// Where in the whole that is.
    pub begins: f64,
    shot: Option<&'a Shot>,
}

impl Input<'_> {
    pub fn arguments(&self) -> Vec<String> {
        let mut args = Vec::new();
        if self.skip > 0.0 || self.shot.is_some() {
            args.extend(["-ss".into(), format!("{:.3}", self.skip)]);
        }
        if let Some(lasts) = self.lasts {
            args.extend(["-t".into(), format!("{lasts:.3}")]);
        }
        args.extend(["-i".into(), self.path.to_string_lossy().into()]);
        args
    }

    fn ends(&self) -> f64 {
        self.lasts.map_or(f64::MAX, |l| self.begins + l)
    }

    /// The beginning of a graph for its pictures: like those of the others,
    /// `rate` a second, with as many as there are to be.
    pub fn alike(&self, of: &Source, rate: u32) -> String {
        let Some(shot) = self.shot else { return String::new() };
        // A file's sound may go on after its last picture.
        format!("{}fps={rate}:start_time=0,tpad=stop_mode=clone:stop_duration=1,", fitted(shot, of))
    }
}

/// A file's pictures as large as the whole's, with black beside them.
fn fitted(shot: &Shot, of: &Source) -> String {
    if (shot.of.w, shot.of.h) == (of.w, of.h) {
        return "setsar=1,".into();
    }
    format!("scale={}:{}:force_original_aspect_ratio=decrease:force_divisible_by=2:flags=bilinear,pad={}:{}:-1:-1,setsar=1,", of.w, of.h, of.w, of.h)
}

impl Edit {
    /// The files that are needed for `parts`, in seconds from `since` on.
    pub fn inputs<'a>(&'a self, clip: &'a Path, since: f64, parts: &[(f64, f64)]) -> Vec<Input<'a>> {
        if self.shots.is_empty() {
            return vec![Input { path: clip, skip: since, lasts: None, begins: since, shot: None }];
        }
        let mut start = 0.0;
        let mut inputs = Vec::new();
        for shot in &self.shots {
            let end = start + shot.lasts();
            let middle = |p: &&(f64, f64)| (start..end).contains(&(since + (p.0 + p.1) / 2.0));
            let here = || parts.iter().filter(middle);
            let first = here().map(|p| since + p.0).fold(f64::MAX, f64::min).max(start);
            let last = here().map(|p| since + p.1).fold(0.0, f64::max).min(end);
            if last > first {
                inputs.push(Input { path: &shot.path, skip: shot.from + first - start, lasts: Some(last - first), begins: first, shot: Some(shot) });
            }
            start = end;
        }
        inputs
    }

    /// The track `k` from `since` on as `[out]`, silent where a file has none.
    pub fn track(&self, inputs: &[Input], since: f64, k: usize, out: &str) -> String {
        const ALIKE: &str = "aformat=sample_rates=48000:sample_fmts=fltp:channel_layouts=stereo";
        if self.shots.is_empty() {
            return format!("[0:a:{k}]aresample=48000,aformat=channel_layouts=stereo[{out}];");
        }
        let mut graph = String::new();
        let mut names = String::new();
        let mut count = 0;
        let mut add = |what: String| {
            graph += &format!("{what}[{out}p{count}];");
            names += &format!("[{out}p{count}]");
            count += 1;
        };
        let silence = |lasts: f64| format!("anullsrc=r=48000:cl=stereo,{ALIKE},atrim=end={lasts:.3},asetpts=PTS-STARTPTS");
        let mut at = since;
        for (n, input) in inputs.iter().enumerate() {
            if input.begins - at > 1e-3 {
                add(silence(input.begins - at));
            }
            let lasts = input.lasts.unwrap_or(0.0);
            let own = input.shot.and_then(|s| s.lanes.iter().position(|l| *l == k));
            add(match own {
                Some(own) => format!("[{n}:a:{own}]aresample=48000:async=1:first_pts=0,{ALIKE},apad=whole_dur={lasts:.3},atrim=end={lasts:.3},asetpts=PTS-STARTPTS"),
                None => silence(lasts),
            });
            at = input.begins + lasts;
        }
        graph + &format!("{names}concat=n={count}:v=0:a=1[{out}];")
    }

    /// Which of `inputs` what is at `at` comes from.
    pub fn input_at(inputs: &[Input], at: f64) -> usize {
        inputs.iter().position(|i| (i.begins..i.ends()).contains(&at)).unwrap_or(0)
    }

    /// The file and the place in it that is seen at `at`, and what makes its
    /// picture as large as the others.
    pub fn seen_in<'a>(&'a self, clip: &'a Path, of: &Source, at: f64) -> (&'a Path, f64, String) {
        match self.shot(at) {
            // There is no picture at the very end of a file.
            Some((shot, start)) => (&shot.path, (shot.from + at - start).min(shot.of.length - 0.05).max(0.0), fitted(shot, of)),
            None => (clip, at, String::new()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLIP: &str = "/c/a.mp4";

    fn source(length: f64, tracks: &[&str]) -> Source {
        Source { length, w: 2560, h: 1600, tracks: tracks.iter().map(|t| t.to_string()).collect(), bytes: (length * 1e6) as u64, ..Default::default() }
    }

    fn own() -> Source {
        source(10.0, &["Overwatch", "Discord"])
    }

    fn joined() -> Edit {
        let mut edit = Edit::none(&own());
        assert!(edit.append((Path::new(CLIP), &own()), Path::new("/c/b.mp4"), &source(20.0, &["Portal", "Spotify", "Discord"])));
        edit
    }

    /// Which second of which file is seen at each of these.
    fn seen(edit: &Edit, at: &[f64]) -> Vec<(String, f64)> {
        let one = |at: &f64| {
            let (path, t, _) = edit.seen_in(Path::new(CLIP), &own(), *at);
            (path.file_stem().unwrap().to_string_lossy().to_string(), (t * 100.0).round() / 100.0)
        };
        at.iter().map(one).collect()
    }

    fn is(name: &str, at: f64) -> (String, f64) {
        (name.into(), at)
    }

    #[test]
    fn another_clip_comes_after_it_and_what_was_left_out_stays_so() {
        let mut edit = Edit::none(&own());
        edit.set_end(8.0, &own());
        edit.append((Path::new(CLIP), &own()), Path::new("/c/b.mp4"), &source(20.0, &["Portal", "Spotify", "Discord"]));
        let of = edit.together(&own());
        assert_eq!((of.length, edit.end, of.bytes), (30.0, 30.0, 30_000_000));
        // A game's sound with a game's, and each program with itself.
        assert_eq!(of.tracks, ["Overwatch", "Discord", "Spotify"]);
        assert_eq!(edit.voices.iter().map(|v| v.on).collect::<Vec<_>>(), [true, false, false]);
        assert_eq!(edit.kept(), [(0.0, 8.0), (10.0, 30.0)]);
        assert_eq!(edit.length(), 28.0);
        assert_eq!(seen(&edit, &[1.0, 9.99, 10.0, 29.99]), [is("a", 1.0), is("a", 9.95), is("b", 0.0), is("b", 19.95)]);
    }

    #[test]
    fn where_two_files_meet_is_an_edge_that_can_fade() {
        let mut edit = joined();
        assert_eq!((edit.seams(), edit.parts()), (vec![10.0], vec![(0.0, 10.0), (10.0, 30.0)]));
        assert_eq!(edit.length(), 30.0);
        (edit.cuts[0].way, edit.cuts[0].takes) = (Way::Fade, 10);
        assert_eq!(edit.length(), 29.0);
        // Both are there, however little is asked for.
        assert!(!edit.asked().is_none(&edit.together(&own())) && !edit.is_the_file(&edit.together(&own())));
    }

    #[test]
    fn parts_change_places_with_all_that_is_done_to_them() {
        let mut edit = joined();
        edit.pace(2.0, 4.0, 0.5);
        edit.zooms = vec![Zoom { from: 12.0, to: 13.0, ..Default::default() }];
        edit.texts = vec![Text { from: 12.0, to: 13.0, ..Default::default() }];
        edit.voices[0].put(Part { from: 9.0, to: 11.0, percent: 0, fade: 0 });
        edit.cuts[0].way = Way::Fade;
        let there = edit.swap((Path::new(CLIP), &own()), (10.0, 30.0), false);
        // Before the last part of the first, which is what is from 4 on.
        assert_eq!(there, Some((4.0, 24.0)));
        assert_eq!(seen(&edit, &[3.0, 5.0, 24.0, 29.0]), [is("a", 3.0), is("b", 1.0), is("a", 4.0), is("a", 9.0)]);
        assert_eq!((edit.paces[0].from, edit.zooms[0].from, edit.texts[0].from), (2.0, 6.0, 6.0));
        let quiet: Vec<_> = edit.voices[0].parts.iter().map(|p| (p.from, p.to)).collect();
        assert_eq!(quiet, [(4.0, 5.0), (29.0, 30.0)]);
        // They still fade into each other.
        assert_eq!(edit.cuts.iter().map(|c| (c.from, c.way)).collect::<Vec<_>>(), [(4.0, Way::Cut), (24.0, Way::Fade)]);
        assert_eq!(edit.together(&own()).length, 30.0);
        // And back: as if nothing had been.
        let back = edit.swap((Path::new(CLIP), &own()), (4.0, 24.0), true);
        assert_eq!((back, edit.shots.len(), edit.voices[0].parts.len()), (Some((10.0, 30.0)), 2, 1));
        assert_eq!(edit.swap((Path::new(CLIP), &own()), (10.0, 30.0), true), None);
    }

    #[test]
    fn a_part_out_of_the_middle_of_the_clip_itself_goes_before_the_rest() {
        let mut edit = Edit::none(&own());
        assert_eq!(edit.swap((Path::new(CLIP), &own()), (6.0, 8.0), false), Some((0.0, 2.0)));
        assert_eq!(seen(&edit, &[1.0, 2.0, 7.9, 8.0]), [is("a", 7.0), is("a", 0.0), is("a", 5.9), is("a", 8.0)]);
        assert_eq!((edit.shots.len(), edit.length()), (3, 10.0));
        // Put back, it is only the clip again.
        assert_eq!(edit.swap((Path::new(CLIP), &own()), (0.0, 2.0), true), Some((6.0, 8.0)));
        assert!(edit.shots.is_empty() && edit.voices.len() == 2);
    }

    #[test]
    fn what_was_cut_out_between_two_stays_between_them() {
        let mut edit = Edit::none(&own());
        edit.cut(4.0, 5.0);
        assert_eq!(edit.swap((Path::new(CLIP), &own()), (5.0, 10.0), false), Some((0.0, 5.0)));
        assert_eq!(edit.kept(), [(0.0, 5.0), (6.0, 10.0)]);
        assert_eq!(seen(&edit, &[0.0, 5.5, 6.0]), [is("a", 5.0), is("a", 4.5), is("a", 0.0)]);
    }

    #[test]
    fn a_part_comes_twice_and_the_clip_is_longer() {
        let mut edit = Edit::none(&own());
        edit.pace(2.0, 3.0, 0.5);
        assert_eq!(edit.twice((Path::new(CLIP), &own()), (2.0, 3.0)), Some((3.0, 4.0)));
        assert_eq!((edit.end, edit.length()), (11.0, 13.0));
        assert_eq!(seen(&edit, &[2.5, 3.5, 4.0]), [is("a", 2.5), is("a", 2.5), is("a", 3.0)]);
        assert!(edit.parts().contains(&(3.0, 4.0)), "{:?}", edit.parts());
    }

    #[test]
    fn there_are_never_more_files_than_fit() {
        let mut edit = Edit::none(&own());
        while edit.append((Path::new(CLIP), &own()), Path::new("/c/b.mp4"), &own()) {}
        assert_eq!(edit.shots.len(), MOST);
        let before = edit.clone();
        assert!(edit.twice((Path::new(CLIP), &own()), (2.0, 3.0)).is_none() && edit == before);
        assert!(edit.swap((Path::new(CLIP), &own()), (2.0, 3.0), false).is_none() && edit == before);
    }

    #[test]
    fn a_file_that_is_gone_takes_its_part_with_it() {
        let mut edit = joined();
        edit.append((Path::new(CLIP), &own()), Path::new("/c/c.mp4"), &source(5.0, &["Overwatch"]));
        edit.set_start(2.0);
        edit.zooms = vec![Zoom { from: 31.0, to: 32.0, ..Default::default() }];
        assert!(!edit.without(Path::new(CLIP), |p| p.ends_with("d.mp4")));
        assert!(edit.without(Path::new(CLIP), |p| p.ends_with("b.mp4")));
        let of = edit.together(&own());
        assert_eq!((edit.start, edit.end, of.length, edit.zooms[0].from), (2.0, 15.0, 15.0, 11.0));
        assert_eq!((of.tracks.len(), edit.voices.len()), (2, 2));
        assert!(edit.without(Path::new(CLIP), |p| p.ends_with("c.mp4")) && edit.shots.is_empty());
        assert_eq!((edit.start, edit.end), (2.0, 10.0));
    }

    #[test]
    fn only_what_is_seen_of_the_files_is_read() {
        let mut edit = joined();
        edit.append((Path::new(CLIP), &own()), Path::new("/c/c.mp4"), &source(5.0, &[]));
        // All of the first but its end, and nothing of the second.
        edit.cut(3.0, 30.0);
        let of = |edit: &Edit, since: f64, parts: &[(f64, f64)]| edit.inputs(Path::new(CLIP), since, parts).iter().map(|i| (i.path.file_stem().unwrap().to_string_lossy().to_string(), i.skip, i.lasts, i.begins)).collect::<Vec<_>>();
        assert_eq!(of(&edit, 0.0, &edit.kept()), [("a".to_string(), 0.0, Some(3.0), 0.0), ("c".to_string(), 0.0, Some(5.0), 30.0)]);
        assert_eq!(of(&edit, 32.0, &[(0.0, 3.0)]), [("c".to_string(), 2.0, Some(3.0), 32.0)]);
        // A clip by itself is read as it always was.
        assert_eq!(of(&Edit::none(&own()), 4.0, &[(0.0, 6.0)]), [("a".to_string(), 4.0, None, 4.0)]);
    }
}
