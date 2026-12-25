//! What of the picture is seen: the shape it is cut to and where, and parts of
//! the clip in which it is gone closer to something. The same sums say where
//! the frame is drawn and what ffmpeg is told. Pure.

use super::edit::{Edit, Source};

/// What a copy's shape can be; that of the clip first.
pub const SHAPES: [(&str, Option<(u32, u32)>); 5] = [("Recorded", None), ("16:9", Some((16, 9))), ("9:16", Some((9, 16))), ("1:1", Some((1, 1))), ("4:5", Some((4, 5)))];
/// As close as one gets.
pub const CLOSEST: f64 = 8.0;
/// How long it can take to get there, in tenths of a second.
pub const EASES: [u32; 7] = [0, 2, 4, 6, 10, 15, 20];
/// Two parts this near follow each other without a moment between them.
const TOUCH: f64 = 0.02;

/// How the picture is cut for all of the clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// One of `SHAPES`.
    pub shape: u8,
    /// All of it is seen in that shape, with itself blurred around it.
    pub whole: bool,
    /// Its middle, in shares of the picture.
    pub x: f64,
    pub y: f64,
    /// How much closer than the largest that fits.
    pub by: f64,
}

impl Default for Frame {
    fn default() -> Self {
        Frame { shape: 0, whole: false, x: 0.5, y: 0.5, by: 1.0 }
    }
}

/// A part of the clip in which it is that much closer to a place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    pub from: f64,
    pub to: f64,
    pub x: f64,
    pub y: f64,
    pub by: f64,
    /// In tenths of a second, there and back.
    pub ease: u32,
}

impl Default for Zoom {
    fn default() -> Self {
        Zoom { from: 0.0, to: 0.0, x: 0.5, y: 0.5, by: 2.0, ease: 4 }
    }
}

/// A part of the picture, in its own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Area {
    /// So large about `(x, y)`, as near to that as it can be within `all`.
    fn about((x, y): (f64, f64), (w, h): (f64, f64), all: (f64, f64)) -> Self {
        let side = |at: f64, long: f64, all: f64| (at - long / 2.0).clamp(0.0, (all - long).max(0.0));
        Area { x: side(x, w, all.0), y: side(y, h, all.1), w, h }
    }

    pub fn middle(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    fn each(&self) -> [f64; 4] {
        [self.x, self.y, self.w, self.h]
    }
}

/// The frame going from one place to another.
struct Move {
    from: Area,
    to: Area,
    at: f64,
    takes: f64,
}

impl Move {
    /// How far it is at `t`, 0 to 1: gently off and gently there.
    fn far(&self, t: f64) -> f64 {
        let e = ((t - self.at) / self.takes).clamp(0.0, 1.0);
        e * e * (3.0 - 2.0 * e)
    }

    /// The same for ffmpeg, whose time is that of the clip `less`.
    fn formula(&self, less: f64) -> String {
        format!("st(0,clip((t-({:.4}))/{:.4},0,1))*ld(0)*(3-2*ld(0))", self.at - less, self.takes)
    }
}

/// `n` as a side of a video: even, and not nothing.
fn even(n: f64) -> u32 {
    ((n / 2.0).round() as u32 * 2).max(2)
}

/// As large as fits within `(w, h)` in the shape of `ratio`.
fn largest(ratio: f64, (w, h): (f64, f64)) -> (f64, f64) {
    if w / h > ratio { (h * ratio, h) } else { (w, w / ratio) }
}

/// The filter that shows `area` of the picture `size` large. `how` it scales.
fn still(area: Area, all: (f64, f64), size: (u32, u32), how: &str) -> String {
    let (w, h) = (even(area.w).min(all.0 as u32), even(area.h).min(all.1 as u32));
    let mut filter = String::new();
    if (w as f64, h as f64) != all {
        filter += &format!(",crop={w}:{h}:{:.0}:{:.0}", area.x, area.y);
    }
    if (w, h) != size {
        filter += &format!(",scale={}:{}:flags={how}", size.0, size.1);
    }
    if filter.is_empty() { filter } else { filter + ",setsar=1" }
}

impl Edit {
    fn shape(&self, of: &Source) -> f64 {
        let named = SHAPES.get(self.frame.shape as usize).and_then(|s| s.1);
        named.map_or(of.w as f64 / of.h.max(1) as f64, |(w, h)| w as f64 / h as f64)
    }

    /// All of the picture is seen, with room around it.
    pub fn is_whole(&self) -> bool {
        self.frame.whole && self.frame.shape != 0
    }

    /// The largest the frame can be.
    fn largest(&self, of: &Source) -> (f64, f64) {
        let all = (of.w as f64, of.h as f64);
        if self.is_whole() { all } else { largest(self.shape(of), all) }
    }

    /// The frame where nothing is gone closer to.
    pub fn base(&self, of: &Source) -> Area {
        let (all, f, (w, h)) = ((of.w as f64, of.h as f64), &self.frame, self.largest(of));
        let by = if self.is_whole() { 1.0 } else { f.by.clamp(1.0, CLOSEST) };
        Area::about((f.x * all.0, f.y * all.1), (w / by, h / by), all)
    }

    /// The frame of `zoom`.
    pub fn area(&self, zoom: &Zoom, of: &Source) -> Area {
        let (all, base, by) = ((of.w as f64, of.h as f64), self.base(of), zoom.by.clamp(1.0, CLOSEST));
        Area::about((zoom.x * all.0, zoom.y * all.1), (base.w / by, base.h / by), all)
    }

    fn moves(&self, of: &Source) -> Vec<Move> {
        let base = self.base(of);
        let mut moves = Vec::new();
        let mut last: Option<(&Zoom, Area)> = None;
        for (k, zoom) in self.zooms.iter().enumerate() {
            let there = self.area(zoom, of);
            let takes = (zoom.ease as f64 / 10.0).min((zoom.to - zoom.from) / 2.0).max(0.001);
            // From one it goes straight to the next.
            let from = last.filter(|(z, _)| zoom.from - z.to < TOUCH).map_or(base, |(_, area)| area);
            moves.push(Move { from, to: there, at: zoom.from, takes });
            if self.zooms.get(k + 1).is_none_or(|next| next.from - zoom.to >= TOUCH) {
                moves.push(Move { from: there, to: base, at: zoom.to - takes, takes });
            }
            last = Some((zoom, there));
        }
        moves
    }

    /// What of the picture is seen at `t`.
    pub fn seen(&self, of: &Source, t: f64) -> Area {
        let mut now = self.base(of).each();
        for m in self.moves(of) {
            let far = m.far(t);
            for (now, (a, b)) in now.iter_mut().zip(m.from.each().into_iter().zip(m.to.each())) {
                *now += (b - a) * far;
            }
        }
        let [x, y, w, h] = now;
        Area { x, y, w, h }
    }

    /// How many lines the picture has, by its shorter side: a tall one that is
    /// 720 wide is no larger than a wide one that is 720 high.
    pub fn lines(&self, of: &Source) -> u32 {
        let (w, h) = self.framed(of);
        w.min(h)
    }

    /// The size of the frame as it was recorded.
    fn framed(&self, of: &Source) -> (u32, u32) {
        let all = (of.w as f64, of.h as f64);
        let (w, h) = if self.is_whole() { largest(self.shape(of), all) } else { (self.base(of).w, self.base(of).h) };
        (even(w), even(h))
    }

    /// How large the copy is.
    pub fn size(&self, of: &Source) -> (u32, u32) {
        let (w, h) = self.framed(of);
        let less = self.height.map_or(1.0, |lines| lines as f64 / w.min(h) as f64).min(1.0);
        (even(w as f64 * less), even(h as f64 * less))
    }

    /// It with all of the picture seen, as one who sets the frame does.
    pub fn unframed(&self) -> Edit {
        Edit { frame: Frame::default(), zooms: Vec::new(), ..self.clone() }
    }

    /// ffmpeg's filters, each with a comma before it, that show what is seen
    /// of the picture from `from` to `to`, `size` large. Its time begins at
    /// `from`; `name` is for what it calls its own.
    pub fn show(&self, of: &Source, (from, to): (f64, f64), size: (u32, u32), how: &str, name: &str) -> String {
        let all = (of.w as f64, of.h as f64);
        if self.is_whole() {
            let inner = fit(self.base(of), size);
            let (w, h) = largest(size.0 as f64 / size.1 as f64, all);
            let around = Area::about((all.0 / 2.0, all.1 / 2.0), (w, h), all);
            // Blurred small: that is little work, and nobody sees it.
            let small = (even(size.0 as f64 / 8.0), even(size.1 as f64 / 8.0));
            let around = still(around, all, small, "area");
            let inside = self.closer(of, (from, to), inner, how);
            let inside = if inside.is_empty() { ",null".into() } else { inside };
            return format!(
                ",split[{name}a][{name}b];[{name}a]null{around},gblur=sigma={:.1},eq=brightness=-0.12,scale={}:{}:flags=bilinear[{name}c];[{name}b]null{inside}[{name}d];[{name}c][{name}d]overlay=(W-w)/2:(H-h)/2,setsar=1",
                small.0.min(small.1) as f64 / 18.0,
                size.0,
                size.1
            );
        }
        self.closer(of, (from, to), size, how)
    }

    /// The same for what goes closer.
    fn closer(&self, of: &Source, (from, to): (f64, f64), size: (u32, u32), how: &str) -> String {
        let all = (of.w as f64, of.h as f64);
        let moves: Vec<Move> = self.moves(of).into_iter().filter(|m| m.at < to && m.at + m.takes > from).collect();
        // Those that are over, and those to come, are not worked out for each
        // picture.
        let mut still_there = self.seen(of, from).each();
        for m in &moves {
            for (now, (a, b)) in still_there.iter_mut().zip(m.from.each().into_iter().zip(m.to.each())) {
                *now -= (b - a) * m.far(from);
            }
        }
        let [x, y, w, h] = still_there;
        if moves.is_empty() {
            return still(Area { x, y, w, h }, all, size, how);
        }
        let at = |k: usize| {
            let mut sum = format!("({:.3}", still_there[k]);
            for m in &moves {
                sum += &format!("+({:.3})*{}", m.to.each()[k] - m.from.each()[k], m.formula(from));
            }
            sum + ")"
        };
        let ((ow, oh), (x, y, w, h)) = (size, (at(0), at(1), at(2), at(3)));
        // All of it is made as large as the frame has to be, and cut out.
        format!(
            ",scale=w='max({ow},2*round(iw*{ow}/{w}/2))':h='max({oh},2*round(ih*{oh}/{h}/2))':eval=frame:flags={how},crop={ow}:{oh}:x='{x}*{ow}/{w}':y='{y}*{oh}/{h}',setsar=1"
        )
    }
}

/// `area` as large as fits a picture of `size`.
fn fit(area: Area, size: (u32, u32)) -> (u32, u32) {
    let (w, h) = largest(area.w / area.h, (size.0 as f64, size.1 as f64));
    (even(w).min(size.0), even(h).min(size.1))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OF: Source = Source { length: 30.0, w: 2560, h: 1600, tracks: Vec::new(), all: false, mixed: false, plain: false, rate: 60, bytes: 225_000_000 };

    fn shaped(shape: u8) -> Edit {
        let mut edit = Edit::none(&OF);
        edit.frame.shape = shape;
        edit
    }

    fn zoom(from: f64, to: f64, x: f64, by: f64) -> Zoom {
        Zoom { from, to, x, y: 0.5, by, ease: 10 }
    }

    #[test]
    fn every_shape_is_as_large_as_the_picture_lets_it_be() {
        let sizes: Vec<_> = (0..5).map(|k| shaped(k).size(&OF)).collect();
        assert_eq!(sizes, [(2560, 1600), (2560, 1440), (900, 1600), (1600, 1600), (1280, 1600)]);
        // Lines are counted along the shorter side.
        let tall = Edit { height: Some(720), ..shaped(2) };
        assert_eq!((tall.size(&OF), tall.lines(&OF)), ((720, 1280), 900));
        // Never larger than it is.
        assert_eq!(Edit { height: Some(1440), ..shaped(2) }.size(&OF), (900, 1600));
        assert_eq!(Edit { height: Some(1080), ..shaped(0) }.size(&OF), (1728, 1080));
    }

    #[test]
    fn the_frame_never_leaves_the_picture() {
        let mut edit = shaped(2);
        (edit.frame.x, edit.frame.by) = (0.0, 2.0);
        assert_eq!(edit.base(&OF), Area { x: 0.0, y: 400.0, w: 450.0, h: 800.0 });
        (edit.frame.x, edit.frame.y) = (1.0, 1.0);
        let a = edit.base(&OF);
        assert_eq!((a.x + a.w, a.y + a.h), (2560.0, 1600.0));
        edit.zooms = vec![zoom(1.0, 5.0, 1.0, 4.0)];
        let a = edit.seen(&OF, 3.0);
        assert_eq!((a.x + a.w, a.w), (2560.0, 112.5));
    }

    #[test]
    fn it_goes_closer_gently_and_back() {
        let mut edit = shaped(0);
        edit.zooms = vec![zoom(10.0, 20.0, 0.25, 2.0)];
        let wide = |t: f64| edit.seen(&OF, t).w;
        assert_eq!([5.0, 10.0, 10.5, 11.0, 15.0, 19.0, 19.5, 20.0].map(wide), [2560.0, 2560.0, 1920.0, 1280.0, 1280.0, 1280.0, 1920.0, 2560.0]);
        let near = edit.seen(&OF, 15.0);
        assert_eq!(near.middle(), (640.0, 800.0));
    }

    #[test]
    fn from_one_part_it_goes_straight_to_the_next() {
        let mut edit = shaped(0);
        edit.zooms = vec![zoom(5.0, 10.0, 0.25, 2.0), zoom(10.0, 15.0, 0.75, 2.0)];
        assert!([9.9, 10.0, 10.5, 11.0].into_iter().all(|t| edit.seen(&OF, t).w == 1280.0));
        assert_eq!((edit.seen(&OF, 9.9).x, edit.seen(&OF, 10.5).x, edit.seen(&OF, 11.0).x), (0.0, 640.0, 1280.0));
    }

    #[test]
    fn only_what_moves_is_worked_out_for_each_picture() {
        let mut edit = shaped(0);
        let show = |edit: &Edit, from, to| edit.show(&OF, (from, to), (2560, 1600), "lanczos", "n");
        assert_eq!(show(&edit, 0.0, 30.0), "");
        edit.zooms = vec![zoom(10.0, 20.0, 0.25, 2.0)];
        assert_eq!(show(&edit, 0.0, 10.0), "");
        assert_eq!(show(&edit, 12.0, 18.0), ",crop=1280:800:0:400,scale=2560:1600:flags=lanczos,setsar=1");
        assert_eq!(show(&edit, 20.0, 30.0), "");
        assert_eq!(show(&edit, 9.0, 18.0).matches("st(0").count(), 6);
        assert_eq!(edit.unframed(), Edit::none(&OF));
    }

    #[test]
    fn all_of_it_is_seen_in_another_shape_with_itself_around_it() {
        let mut edit = shaped(2);
        edit.frame.whole = true;
        assert_eq!((edit.size(&OF), edit.base(&OF).w), ((900, 1600), 2560.0));
        let show = edit.show(&OF, (0.0, 30.0), (900, 1600), "lanczos", "n0");
        assert!(show.contains("gblur") && show.contains("[n0b]null,scale=900:562:flags=lanczos,setsar=1[n0d]"), "{show}");
        // In its own shape there is nothing around it.
        edit.frame.shape = 0;
        assert!(!edit.is_whole());
    }
}
