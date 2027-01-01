//! The small pictures of the files one can go to: a row of them that glides under a mark, the
//! file shown always in the middle of it.

use std::any::Any;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use qxtui::core::canvas::Canvas;
use qxtui::core::{App, Cancel, Cx, Picture};
use qxtui::render::TextStyle;
use qxtui::terminal::pictures::{Colors, Format, Frames};
use qxtui::{Point, Rect, Size};

use super::blend::{Area, Pixels, paste};
use super::signs::{self, Sign};
use super::thumbs::{Edge, Thumbs};
use super::tones::Tones;
use super::{Types, media};

/// The rows it takes.
pub const HIGH: i32 = 4;
/// The most files to each side of the middle one.
const SIDES: usize = 6;
/// How many small pictures are fetched from the cache at a time, and how many are made.
const LANES: (usize, usize) = (4, 2);
/// Past this many, those out of view are dropped.
const KEPT: usize = 120;
/// How much there is of the files beside the one shown, and of one under the pointer.
const BESIDE: f32 = 0.4;
const POINTED: f32 = 0.75;
/// When it is tried again to draw what the terminal had no memory for.
pub const AGAIN: Duration = Duration::from_millis(12);

/// How large everything in it is, in its own pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Measure {
    small: Size,
    large: Size,
    gap: i32,
    round: f32,
    /// The line under the file shown: how wide, and from where to the bottom.
    mark: (f32, f32),
    high: i32,
}

impl Measure {
    /// Where only half blocks show pictures a pixel is one of them: an edge between two would
    /// be neither colour.
    fn of(cell: Size, colors: Colors) -> Self {
        if colors != Colors::Full {
            let (small, large) = (Size::new(9, 5), Size::new(12, 7));
            return Self { small, large, gap: 1, round: 0.0, mark: (4.0, 7.0), high: 2 * HIGH };
        }
        let part = |of24: i32| (of24 * cell.h + 12) / 24;
        Self {
            small: Size::new(part(108), part(62)),
            large: Size::new(part(148), part(84)),
            gap: part(14),
            round: part(8) as f32,
            mark: (part(28) as f32, part(92) as f32),
            high: HIGH * cell.h,
        }
    }

    /// How many files have room to each side in a row of `wide` pixels.
    fn sides(&self, wide: i32) -> usize {
        let room = (wide - self.large.w) / 2 / (self.small.w + self.gap).max(1);
        (room.max(0) as usize).min(SIDES)
    }

    fn wide(&self, sides: usize) -> i32 {
        self.large.w + 2 * sides as i32 * (self.small.w + self.gap)
    }

    /// Where a file stands that is `off` files from the middle of a row of `wide` pixels: its
    /// left, its top and its size.
    fn place(&self, wide: i32, off: f32) -> ([i32; 2], Size) {
        let near = (1.0 - off.abs()).max(0.0);
        let between =
            |small: i32, large: i32| (small as f32 + (large - small) as f32 * near).round() as i32;
        let size =
            Size::new(between(self.small.w, self.large.w), between(self.small.h, self.large.h));
        let first = (self.small.w + self.large.w) as f32 / 2.0 + self.gap as f32;
        let next = (self.small.w + self.gap) as f32;
        let far = off.abs().min(1.0) * first + (off.abs() - 1.0).max(0.0) * next;
        let middle = wide as f32 / 2.0 + far.copysign(off);
        let room = if self.round > 0.0 { self.high } else { self.mark.1 as i32 };
        ([(middle - size.w as f32 / 2.0).round() as i32, (room - size.h) / 2], size)
    }
}

/// A small picture as it lies in the middle, and as it lies beside that.
struct Thumb {
    large: Vec<u8>,
    small: Vec<u8>,
}

/// How far the small picture of a file has come.
enum Held {
    /// It is being fetched from the cache.
    Quick(Cancel),
    /// It is not there and has to be made.
    Unmade,
    Slow(Cancel),
    Made(Thumb),
    /// There is none; the character of its kind.
    Without(Thumb, &'static str),
}

/// What a job found.
struct Fetched {
    path: PathBuf,
    of: Set,
    /// `None`: not in the cache.
    found: Option<Held>,
}

/// What the pictures were made for.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Set {
    cell: Size,
    colors: Colors,
    tones: Tones,
}

pub struct Strip {
    types: Types,
    thumbs: Thumbs,
    set: Option<Set>,
    held: HashMap<PathBuf, Held>,
    /// Pictures of another size of letters or in other colours, and their size: each stands in
    /// for the new one until that is there.
    before: HashMap<PathBuf, (Vec<u8>, Size)>,
    /// The file in the middle, with parts of one while it glides.
    pub at: f32,
    /// The file under the pointer.
    over: Option<usize>,
    area: Rect,
    screen: Option<(Picture, Frames, Size)>,
    drawn: bool,
    /// Its picture is a new one that has no frame yet.
    is_bare: bool,
}

impl Strip {
    pub fn new(types: Types, thumbs: Thumbs) -> Self {
        Self {
            types,
            thumbs,
            set: None,
            held: HashMap::new(),
            before: HashMap::new(),
            at: 0.0,
            over: None,
            area: Rect::default(),
            screen: None,
            drawn: false,
            is_bare: false,
        }
    }

    /// Its cells in the middle of `room` for a row of `count` files.
    fn laid(&self, room: Rect, set: &Set) -> (Rect, Measure, usize) {
        let measure = Measure::of(set.cell, set.colors);
        let pixel = if set.colors == Colors::Full { set.cell.w.max(1) } else { 1 };
        let sides = measure.sides(room.w * pixel);
        // as odd or even as the room, else its middle is not the middle of that
        let wide = (measure.wide(sides) + pixel - 1) / pixel;
        let wide = (wide + (room.w - wide).rem_euclid(2)).min(room.w);
        (Rect::new(room.x + (room.w - wide) / 2, room.y, wide, room.h), measure, sides)
    }

    /// Draws it for `files` into the cells of `room`, and has their pictures fetched. `at` is
    /// the file shown, `is_seen` whether the row is on the screen. `false` when the terminal has
    /// no memory for it now.
    pub fn draw<A: App, E: 'static>(
        &mut self,
        cx: &mut Cx<'_, A, E>,
        room: Rect,
        files: &[PathBuf],
        at: usize,
        is_seen: bool,
    ) -> bool
    where
        A::Msg: Send,
    {
        let (cell, colors) = (cx.ui.cell_pixels(), cx.ui.pictures_can().colors);
        // half blocks are the same for letters of any size
        let is_told = cell.w > 0 && cell.h > 0 && colors == Colors::Full;
        let cell = if is_told { cell } else { Size::new(8, 16) };
        let tones = Tones::of(cx.ui.theme());
        let set = Set { cell, colors, tones };
        let alike = |last: Set| {
            let Tones { accent, level, on_accent, .. } = tones;
            Set { tones: Tones { accent, level, on_accent, ..last.tones }, ..last } == set
        };
        if self.set != Some(set) && self.set.is_some_and(alike) {
            // the pictures have nothing of the accent: only the line under one does
            (self.set, self.drawn) = (Some(set), false);
        } else if self.set != Some(set) {
            self.stop();
            if let Some(last) = self.set {
                let size = Measure::of(last.cell, last.colors).large;
                self.before.extend(self.held.drain().filter_map(|(path, held)| match held {
                    Held::Made(thumb) | Held::Without(thumb, _) => {
                        Some((path, (thumb.large, size)))
                    }
                    _ => None,
                }));
            }
            (self.set, self.drawn) = (Some(set), false);
        }
        let (area, measure, sides) = self.laid(room, &set);
        self.fetch(cx, &set, &measure, files, at, sides + 2);
        let wide = if colors == Colors::Full { area.w * cell.w } else { area.w };
        let size = Size::new(wide, measure.high);
        if size.w <= 0 || (self.drawn && self.area == area) {
            return true;
        }
        self.area = area;
        let mut bytes = vec![0; size.w as usize * size.h as usize * 4];
        self.compose(&mut Pixels { bytes: &mut bytes, size }, &measure, sides, files);
        // a terminal may take a frame of a picture nobody sees only once it is seen again, and
        // shows the one before until then; the first of a new picture it takes at once
        let is_late = !is_seen && !self.is_bare;
        if is_late || self.screen.as_ref().is_none_or(|(.., last)| *last != size) {
            let (picture, frames) = cx.ui.video(size, Format::Rgba);
            self.screen = Some((picture, frames, size));
        }
        if let Some((_, frames, _)) = &mut self.screen {
            self.drawn = frames.put(&bytes, size.w as usize * 4);
            self.is_bare = !self.drawn;
        }
        self.drawn
    }

    /// Puts the files round [`Strip::at`] into `whole`.
    fn compose(&self, whole: &mut Pixels<'_>, measure: &Measure, sides: usize, files: &[PathBuf]) {
        let Some(Set { tones, .. }) = self.set else { return };
        let wide = whole.size.w;
        let first = (self.at.floor() as usize).saturating_sub(sides);
        let last = (self.at.ceil() as usize + sides).min(files.len().saturating_sub(1));
        for n in first..=last {
            let Some(path) = files.get(n) else { break };
            let off = n as f32 - self.at;
            let near = (1.0 - off.abs()).max(0.0);
            let beside = if self.over == Some(n) { POINTED } else { BESIDE };
            // one that comes in or goes out at an end does so by and by
            let there = (sides as f32 + 1.0 - off.abs()).clamp(0.0, 1.0);
            let alpha = (beside + (1.0 - beside) * near) * there;
            let (at, size) = measure.place(wide, off);
            match self.held.get(path) {
                Some(Held::Made(thumb) | Held::Without(thumb, _)) => {
                    if size == measure.small {
                        paste(whole, at, &thumb.small, size, alpha);
                    } else if size == measure.large {
                        paste(whole, at, &thumb.large, size, alpha);
                    } else {
                        paste(whole, at, &scaled(&thumb.large, measure.large, size), size, alpha);
                    }
                }
                _ if self.before.contains_key(path) => {
                    let (last, of) = &self.before[path];
                    paste(whole, at, &scaled(last, *of, size), size, alpha);
                }
                _ => {
                    let [x, y] = at.map(|side| side as f32);
                    let tile = [x, y, x + size.w as f32, y + size.h as f32];
                    whole.lay(tile, measure.round, ground(&tones), alpha);
                }
            }
        }
        let left = ((wide as f32 - measure.mark.0) / 2.0).round();
        let mark = [left, measure.mark.1, left + measure.mark.0, measure.high as f32];
        let round = if measure.round > 0.0 { (mark[3] - mark[1]) / 2.0 } else { 0.0 };
        whole.lay(mark, round, tones.accent, 1.0);
    }

    pub fn paint(&self, canvas: &mut Canvas<'_>, files: &[PathBuf]) {
        let (Some((picture, ..)), Some(set)) = (&self.screen, &self.set) else { return };
        canvas.picture(self.area, picture.id(), self.area, set.tones.stage);
        if set.colors == Colors::Full || self.at.fract() != 0.0 {
            return;
        }
        // a sign has no room in five rows of pixels
        let (measure, wide) = (Measure::of(set.cell, set.colors), self.area.w);
        let sides = measure.sides(wide) as isize;
        for off in -sides..=sides {
            let Some(path) = (self.at as usize).checked_add_signed(off).and_then(|n| files.get(n))
            else {
                continue;
            };
            let Some(Held::Without(_, letter)) = self.held.get(path) else { continue };
            let (at, size) = measure.place(wide, off as f32);
            let alpha = if off == 0 { 1.0 } else { BESIDE };
            let over = |ink| set.tones.stage.mix(ink, alpha);
            let style =
                TextStyle { fg: over(set.tones.dim), bg: over(ground(&set.tones)), bold: false };
            canvas.text(self.area.x + at[0] + size.w / 2, self.area.y + 1, letter, style);
        }
    }

    /// The file at a point of the screen.
    pub fn hit(&self, at: Point, count: usize) -> Option<usize> {
        let set = self.set.filter(|_| self.area.contains(at.x, at.y))?;
        let measure = Measure::of(set.cell, set.colors);
        let pixel = if set.colors == Colors::Full { set.cell.w } else { 1 };
        let (x, wide) = ((at.x - self.area.x) * pixel + pixel / 2, self.area.w * pixel);
        let sides = measure.sides(wide) as isize;
        let within = |off: &isize| {
            let ([left, _], size) = measure.place(wide, *off as f32);
            (left..left + size.w).contains(&x)
        };
        let off = (-sides..=sides).find(within)?;
        (self.at.round() as usize).checked_add_signed(off).filter(|&n| n < count)
    }

    /// Says which file the pointer is over; `true` if that is news.
    pub fn point(&mut self, over: Option<usize>) -> bool {
        let news = self.over != over;
        self.over = over;
        self.drawn &= !news;
        news
    }

    /// The row stands somewhere else now.
    pub fn go(&mut self, at: f32) {
        self.drawn &= self.at == at;
        self.at = at;
    }

    /// Takes in what a job found; `false` if that was none of its jobs.
    pub fn received(&mut self, what: Box<dyn Any + Send>) -> bool {
        let Ok(fetched) = what.downcast::<Fetched>() else { return false };
        let Fetched { path, of, found } = *fetched;
        if self.set == Some(of) {
            if found.is_some() {
                self.before.remove(&path);
            }
            self.held.insert(path, found.unwrap_or(Held::Unmade));
            self.drawn = false;
        }
        true
    }

    /// Its picture, and the place that was drawn for last if it is the one it has now.
    #[cfg(test)]
    pub fn stands(&self) -> (Option<qxtui::core::PictureId>, Option<f32>) {
        (self.screen.as_ref().map(|(picture, ..)| picture.id()), self.drawn.then_some(self.at))
    }

    /// Has the terminal shown again what it lost. Worth a call now and then.
    pub fn keep(&mut self) {
        if let Some((_, frames, _)) = &mut self.screen {
            _ = frames.wait(Duration::ZERO);
        }
    }

    /// Gives up all that is being made.
    pub fn stop(&mut self) {
        self.held.retain(|_, held| match held {
            Held::Quick(cancel) | Held::Slow(cancel) => {
                cancel.cancel();
                false
            }
            _ => true,
        });
    }

    /// Has the pictures fetched of the files up to `far` from `at`, the nearest first.
    fn fetch<A: App, E: 'static>(
        &mut self,
        cx: &mut Cx<'_, A, E>,
        set: &Set,
        measure: &Measure,
        files: &[PathBuf],
        at: usize,
        far: usize,
    ) where
        A::Msg: Send,
    {
        let after = |by: usize| at.checked_add(by).and_then(|n| files.get(n));
        let before = |by: usize| at.checked_sub(by).and_then(|n| files.get(n));
        let around = (1..=far).flat_map(|by| [after(by), before(by)]);
        let wanted: Vec<&PathBuf> =
            std::iter::once(files.get(at)).chain(around).flatten().collect();
        self.before.retain(|path, _| wanted.contains(&path));
        let many = self.held.len() > KEPT;
        self.held.retain(|path, held| {
            let stays = wanted.contains(&path);
            match held {
                Held::Quick(cancel) | Held::Slow(cancel) if !stays => cancel.cancel(),
                _ => return stays || !many,
            }
            false
        });
        let count = |is: fn(&Held) -> bool| self.held.values().filter(|held| is(held)).count();
        let mut quick = LANES.0.saturating_sub(count(|held| matches!(held, Held::Quick(_))));
        let mut slow = LANES.1.saturating_sub(count(|held| matches!(held, Held::Slow(_))));
        for path in wanted {
            let makes = match self.held.get(path) {
                None if quick > 0 => false,
                Some(Held::Unmade) if slow > 0 => true,
                _ => continue,
            };
            *(if makes { &mut slow } else { &mut quick }) -= 1;
            let (thumbs, types) = (self.thumbs.clone(), Arc::clone(&self.types));
            let (file, of, measure) = (path.clone(), *set, *measure);
            let cancel = cx.ui.spawn(move |cancel| {
                let found = fetched(&file, &of, &measure, &thumbs, &types, makes, cancel);
                Box::new(Fetched { path: file, of, found })
            });
            self.held
                .insert(path.clone(), if makes { Held::Slow(cancel) } else { Held::Quick(cancel) });
        }
    }
}

/// The ground of a file without a picture.
fn ground(tones: &Tones) -> qxtui::Color {
    tones.body.mix(tones.text, 0.08)
}

/// The small picture of `file`; `None` if it is not in the cache and none is to be made.
fn fetched(
    file: &Path,
    set: &Set,
    measure: &Measure,
    thumbs: &Thumbs,
    types: &Types,
    makes: bool,
    cancel: &Cancel,
) -> Option<Held> {
    // one size for every terminal and size of letters: what the grid shows is mostly there
    let edge = Edge::filling(if set.colors == Colors::Full { measure.large.w } else { 1 });
    let thumb = match thumbs.cached(file, edge) {
        Some(thumb) => Some(thumb),
        None if !makes => return None,
        None => thumbs.get(file, &types(file), edge, cancel).ok(),
    };
    let filled = |size| {
        let png = Arc::clone(&thumb.as_ref()?.png);
        media::cover(png, size, cancel).ok()
    };
    let round = |mut bytes: Vec<u8>, size: Size| {
        if measure.round > 0.0 {
            let shape: Area = [0.0, 0.0, size.w as f32, size.h as f32];
            Pixels { bytes: &mut bytes, size }.round(shape, measure.round);
        }
        bytes
    };
    let (small, large) = (measure.small, measure.large);
    if let Some(bytes) = filled(large) {
        let less = scaled(&bytes, large, small);
        return Some(Held::Made(Thumb { large: round(bytes, large), small: round(less, small) }));
    }
    let sign = if types(file).starts_with("audio/") { Sign::Note } else { Sign::Page };
    let tile =
        |size| round(tile(size, &set.tones, (set.colors == Colors::Full).then_some(sign)), size);
    let letter = if sign == Sign::Note { "♪" } else { "≡" };
    Some(Held::Without(Thumb { large: tile(large), small: tile(small) }, letter))
}

/// What stands for a file without a picture.
fn tile(size: Size, tones: &Tones, sign: Option<Sign>) -> Vec<u8> {
    let ground = ground(tones);
    let [r, g, b] = [ground.r(), ground.g(), ground.b()];
    let mut bytes = [r, g, b, 255].repeat(size.w as usize * size.h as usize);
    let Some(sign) = sign else { return bytes };
    let side = (size.h * 2 / 5).clamp(1, 256);
    let covered = signs::covered(sign, side as u16);
    let ink = [tones.dim.r(), tones.dim.g(), tones.dim.b()];
    let shape: Vec<u8> = covered.iter().flat_map(|&part| [ink[0], ink[1], ink[2], part]).collect();
    let at = [(size.w - side) / 2, (size.h - side) / 2];
    paste(&mut Pixels { bytes: &mut bytes, size }, at, &shape, Size::new(side, side), 1.0);
    bytes
}

/// `from` of `size` pixels in another size: each new pixel is the middle of those it covers.
fn scaled(from: &[u8], size: Size, to: Size) -> Vec<u8> {
    /// Which pixels each new one covers, and how much of the first and the last of them.
    fn covers(from: i32, to: i32) -> impl Fn(i32) -> (usize, usize, f32, f32) {
        let step = from as f32 / to.max(1) as f32;
        move |n| {
            let (first, last) = (n as f32 * step, ((n + 1) as f32 * step).min(from as f32));
            let end = (last.ceil() as usize).max(first as usize + 1).min(from as usize);
            (first as usize, end, 1.0 - first.fract(), 1.0 - (end as f32 - last))
        }
    }
    let (columns, rows) = (covers(size.w, to.w), covers(size.h, to.h));
    let mut bytes = Vec::with_capacity(to.w as usize * to.h as usize * 4);
    for y in 0..to.h {
        let (top, bottom, above, below) = rows(y);
        for x in 0..to.w {
            let (left, right, before, after) = columns(x);
            let (mut sum, mut all) = ([0.0_f32; 4], 0.0);
            for row in top..bottom {
                let mut high = if row == top { above } else { 1.0 };
                if row + 1 == bottom {
                    high = high.min(below);
                }
                for column in left..right {
                    let mut part = if column == left { before } else { 1.0 };
                    if column + 1 == right {
                        part = part.min(after);
                    }
                    let at = (row * size.w as usize + column) * 4;
                    for (sum, value) in sum.iter_mut().zip(&from[at..at + 4]) {
                        *sum += f32::from(*value) * part * high;
                    }
                    all += part * high;
                }
            }
            bytes.extend(sum.map(|value| (value / all.max(f32::EPSILON)).round() as u8));
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use qxtui::core::theme::Theme;

    use super::*;

    /// The colours of a terminal and the size of its cells.
    const LOOKS: [(Colors, Size); 3] = [
        (Colors::Full, Size { w: 12, h: 24 }),
        (Colors::Full, Size { w: 9, h: 19 }),
        (Colors::Blocks, Size { w: 12, h: 24 }),
    ];

    fn strip(colors: Colors, cell: Size, room: i32) -> Strip {
        let types: Types = Arc::new(|_| "image/png".to_owned());
        let mut strip = Strip::new(types, Thumbs::new(Path::new("/nowhere")));
        let set = Set { cell, colors, tones: Tones::of(&Theme::default()) };
        strip.area = strip.laid(Rect::new(3, 20, room, HIGH), &set).0;
        strip.set = Some(set);
        strip
    }

    #[test]
    fn the_small_pictures_stand_in_even_gaps_to_both_sides() {
        for (colors, cell) in LOOKS {
            let measure = Measure::of(cell, colors);
            let sides = measure.sides(1200) as i32;
            // an even and an odd row: the middle one is in the middle of either
            for wide in [measure.wide(sides as usize), measure.wide(sides as usize) + 1] {
                let row: Vec<_> =
                    (-sides..=sides).map(|off| measure.place(wide, off as f32)).collect();
                for pair in row.windows(2) {
                    let gap = pair[1].0[0] - (pair[0].0[0] + pair[0].1.w);
                    assert!((gap - measure.gap).abs() <= 1, "{gap} in {colors:?} {cell:?}");
                }
                let ([first, _], (last, size)) = (row[0].0, row[row.len() - 1]);
                let after = wide - (last[0] + size.w);
                assert!(first >= 0 && (first - after).abs() <= 1, "{first} and {after}");
            }
        }
    }

    #[test]
    fn a_click_is_for_the_file_that_lies_there() {
        for (colors, cell) in LOOKS {
            let mut strip = strip(colors, cell, 100);
            let (y, count) = (strip.area.y + 1, 9);
            let row = |strip: &Strip| -> Vec<Option<usize>> {
                let area = strip.area;
                (area.x..area.right()).map(|x| strip.hit(Point::new(x, y), count)).collect()
            };
            strip.at = 4.0;
            let hit = row(&strip);
            assert_eq!(hit[hit.len() / 2], Some(4), "{colors:?} {cell:?}");
            let mut files: Vec<usize> = hit.iter().flatten().copied().collect();
            files.dedup();
            let sides = Measure::of(cell, colors).sides(1200).min(4);
            assert_eq!(files, (4 - sides..=4 + sides).collect::<Vec<_>>(), "{hit:?}");
            // before the first and after the last there is nothing to go to
            strip.at = 8.0;
            let hit = row(&strip);
            assert_eq!(hit.iter().flatten().max(), Some(&8));
            assert_eq!(hit.last(), Some(&None));
            assert_eq!(strip.hit(Point::new(strip.area.x, strip.area.y - 1), count), None);
        }
    }

    #[test]
    fn the_file_shown_is_brighter_than_those_beside_it() {
        let mut strip = strip(Colors::Blocks, Size::new(12, 24), 80);
        let (set, files) = (strip.set.unwrap(), ["a", "b", "c"].map(PathBuf::from));
        let measure = Measure::of(set.cell, set.colors);
        let white = |size: Size| vec![255; (size.w * size.h * 4) as usize];
        for file in &files {
            let thumb = Thumb { large: white(measure.large), small: white(measure.small) };
            strip.held.insert(file.clone(), Held::Made(thumb));
        }
        strip.at = 1.0;
        let size = Size::new(strip.area.w, measure.high);
        let covered = |strip: &Strip, off: f32| {
            let mut bytes = vec![0; (size.w * size.h * 4) as usize];
            let mut whole = Pixels { bytes: &mut bytes, size };
            strip.compose(&mut whole, &measure, measure.sides(size.w), &files);
            let ([x, y], of) = measure.place(size.w, off);
            bytes[(((y + of.h / 2) * size.w + x + of.w / 2) * 4 + 3) as usize]
        };
        let beside = covered(&strip, 1.0);
        assert_eq!((covered(&strip, 0.0), covered(&strip, -1.0)), (255, beside));
        assert!((90..115).contains(&beside), "{beside}");
        assert_eq!(covered(&strip, 2.0), 0);
        assert!(strip.point(Some(2)) && !strip.point(Some(2)));
        assert!(covered(&strip, 1.0) > beside + 50);
    }
}
