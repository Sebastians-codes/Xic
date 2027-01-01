//! What follows the pointer while files are dragged: up to three of them as prints, one lying on
//! the other, and under them the name or the count with what letting go does. A picture where
//! the terminal or the window system shows one, cells where not.

mod small;

use std::f32::consts::PI;
use std::path::PathBuf;
use std::sync::{Arc, mpsc};

use desk::shade;
use qxtui::core::theme::{Theme, ThemeRole};
use qxtui::core::{Cancel, DragPicture, DropEffect};
use qxtui::render::width;
use qxtui::{Color, Point, Size};

use super::folder_art::{self, Pose, Tones};
use super::image::{self, Image, Rgb, circle, rgb, rounded};
use super::kind::Kind;
use super::letters::{Letters, Weight, Words};
use crate::desktop::places::PlaceKind;
use crate::preview::{Edge, Thumb, Thumbs, Types, cut, media};

pub use small::Small;

/// As many as are told apart at a glance.
pub const MOST: usize = 3;

/// One of the files that are dragged.
pub struct Thing {
    pub path: PathBuf,
    pub kind: Kind,
    pub ink: Color,
    pub ending: String,
    pub known: Option<PlaceKind>,
    /// Whether its small picture is made where there is none yet.
    pub pictured: bool,
    /// What a folder shows of its inside.
    pub photos: Arc<[Image]>,
}

/// What is to be drawn.
pub struct Order {
    /// The one that was taken hold of first.
    pub things: Vec<Thing>,
    /// The name or the count, and what is said where the letters of the first can't be drawn.
    pub label: [String; 2],
    pub cell: Size,
    pub colours: Colours,
}

#[derive(Clone, Copy)]
pub struct Colours {
    /// Of folders, by what they hold.
    tones: [Tones; 3],
    page: Color,
    ground: Color,
    title: Color,
    /// Of a mark: what letting go does, and that it does nothing.
    does: Color,
    refuses: Color,
}

impl Colours {
    pub fn of(theme: &Theme) -> Self {
        Self {
            tones: shade::all(theme).map(|accent| Tones::of(accent, theme, 0.0)),
            page: theme.faint,
            ground: theme.get(ThemeRole::Bar),
            title: theme.title,
            does: Mark::Move.ground(theme),
            refuses: Mark::Not.ground(theme),
        }
    }
}

/// The rim of a print, as the photos in a folder have it.
const PAPER: Rgb = [232, 232, 236];
/// Prints are drawn this much larger than they are shown, so that they stay sharp when turned.
const FINE: f32 = 2.0;
/// The height of a cell that everything here is measured for.
const CELL: f32 = 24.0;
/// The pixel the pointer holds.
const HOLD: (f32, f32) = (120.0, 206.0);
/// Where the prints lie, by their middle and turn in degrees, from the first in front to the
/// last behind it; one by itself is larger.
const ALONE: (f32, f32, f32) = (182.0, 152.0, -4.0);
const FAN: [(f32, f32, f32); MOST] =
    [(172.0, 150.0, -5.0), (200.0, 134.0, 5.0), (236.0, 128.0, 14.0)];
/// What they shrink to over a target with more to say, and about which place.
const SMALLER: f32 = 0.72;
const ABOUT: (f32, f32) = (120.0, 192.0);
/// Where the words begin, and their middle.
const PILL: (f32, f32) = (132.0, 192.0);
const LETTERS: f32 = 15.0;
/// The letters of an ending on a page.
const ENDING: f32 = 14.0;
/// How much higher all hangs over a target with more to say: the line under the pointer holds
/// its name.
const LIFT: f32 = 22.0;

/// The height of the letters under the prints and of those on them, where a cell is this large.
pub fn heights(cell: Size) -> [(Weight, u32); 2] {
    let s = cell.h as f32 / CELL;
    let of = |high: f32| (high * s).round().max(1.0) as u32;
    [(Weight::Plain, of(LETTERS)), (Weight::Bold, of(ENDING * FINE))]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Move,
    Copy,
    Not,
}

impl Mark {
    fn of(answer: Option<DropEffect>) -> Option<Self> {
        Some(match answer? {
            DropEffect::None => Mark::Not,
            DropEffect::Move => Mark::Move,
            DropEffect::Copy | DropEffect::Link => Mark::Copy,
        })
    }

    fn ground(self, theme: &Theme) -> Color {
        if self == Mark::Not { theme.danger } else { theme.accent }
    }

    fn letter(self) -> &'static str {
        match self {
            Mark::Move => " → ",
            Mark::Copy => " + ",
            Mark::Not => " × ",
        }
    }
}

impl Order {
    /// The width of a print, [`FINE`] times as large as it is shown.
    fn wide(&self) -> f32 {
        let wide = if self.things.len() == 1 { 118.0 } else { 104.0 };
        wide * FINE * self.cell.h as f32 / CELL
    }

    /// The size of the small pictures that fill a print.
    fn edge(&self) -> Edge {
        Edge::filling(self.wide() as i32)
    }

    /// As much of a small picture as its print holds.
    fn photo(&self, thumb: Thumb, cancel: &Cancel) -> Option<Image> {
        let (_, inner) = print_sizes(self.wide(), thumb.size.w >= thumb.size.h);
        let rgba = media::cover(thumb.png, inner, cancel).ok()?;
        Some(Image { w: inner.w as usize, h: inner.h as usize, rgba })
    }

    /// The small pictures there are of the things, each as large as its print holds. For a job.
    pub fn photos(&self, thumbs: &Thumbs, cancel: &Cancel) -> Vec<Option<Image>> {
        let photo = |thing: &Thing| {
            if thing.kind == Kind::Folder {
                return None;
            }
            let edges = [self.edge(), Edge::Normal];
            let thumb = edges.into_iter().find_map(|edge| thumbs.cached(&thing.path, edge))?;
            self.photo(thumb, cancel)
        };
        // each a program of its own
        std::thread::scope(|all| {
            let photo = &photo;
            let made: Vec<_> =
                self.things.iter().map(|thing| all.spawn(move || photo(thing))).collect();
            made.into_iter().map(|made| made.join().ok().flatten()).collect()
        })
    }

    /// Makes the small pictures that `photos` lacks, and tells `more` whenever some are there:
    /// a video's takes long, and holds up no other. What can't be read stays without. For a job.
    pub fn make_photos(
        &self,
        photos: &mut [Option<Image>],
        (thumbs, types): (&Thumbs, &Types),
        cancel: &Cancel,
        mut more: impl FnMut(&[Option<Image>]),
    ) {
        let (done, made) = mpsc::channel();
        std::thread::scope(|all| {
            for (at, thing) in self.things.iter().enumerate() {
                if !thing.pictured || photos[at].is_some() {
                    continue;
                }
                let done = done.clone();
                all.spawn(move || {
                    let mime = types(&thing.path);
                    let thumb = thumbs.get(&thing.path, &mime, self.edge(), cancel).ok();
                    if let Some(photo) = thumb.and_then(|thumb| self.photo(thumb, cancel)) {
                        _ = done.send((at, photo));
                    }
                });
            }
            drop(done);
            while let Ok(first) = made.recv() {
                for (at, photo) in std::iter::once(first).chain(made.try_iter()) {
                    photos[at] = Some(photo);
                }
                more(photos);
            }
        });
    }

    /// The things as prints that hold these photos, each flat. For a job.
    fn prints(&self, photos: &[Option<Image>], letters: &Letters, cancel: &Cancel) -> Vec<Image> {
        let wide = self.wide();
        let print = |(thing, photo): (&Thing, &Option<Image>)| {
            if thing.kind == Kind::Folder {
                let (w, h) = (wide as usize, (wide * 0.8) as usize);
                let tones = folder_art::holds(thing.known).accent_of(self.colours.tones);
                return folder_art::folder(thing.known, &thing.photos, Pose::REST, w, h, tones);
            }
            let (size, inner) = print_sizes(wide, photo.as_ref().is_some_and(|p| p.w >= p.h));
            let mut print = Image::new(size.w as usize, size.h as usize);
            let rim = ((size.w - inner.w) / 2) as usize;
            print.lay(&plate(0.0, 0.0, size.w as f32, size.h as f32, rim as f32), PAPER);
            match photo {
                Some(photo) => {
                    print.put(photo, rim, rim);
                    if thing.kind == Kind::Video {
                        play(&mut print);
                    }
                }
                None => print.put(&self.page(thing, inner, letters, cancel), rim, rim),
            }
            print
        };
        self.things.iter().zip(photos).map(print).collect()
    }

    /// The pictures of a drag of these things, one for each answer; none where no letters can
    /// be drawn. For a job.
    pub fn pictures(
        &self,
        photos: &[Option<Image>],
        letters: &Letters,
        cancel: &Cancel,
    ) -> Vec<DragPicture> {
        let [(weight, high), _] = heights(self.cell);
        let mut said = self.label.iter();
        let Some(words) = said.find_map(|line| letters.say(line, weight, high, cancel)) else {
            return Vec::new();
        };
        let prints = self.prints(photos, letters, cancel);
        let s = self.cell.h as f32 / CELL;
        let pill = |mark| pill(&words, mark, &self.colours, s);
        let laid = |by: f32, wide: usize| {
            // the shadow of the last print reaches as far, whatever the words
            let wide = (((PILL.0 + 24.0) * s) as usize + wide).max((320.0 * s) as usize);
            let mut sheet = Layer::new(wide, (240.0 * s) as usize);
            let places = if prints.len() == 1 { &[ALONE][..] } else { &FAN };
            for (print, &(x, y, turn)) in prints.iter().zip(places).rev() {
                let (x, y) = (ABOUT.0 + (x - ABOUT.0) * by, ABOUT.1 + (y - ABOUT.1) * by);
                let turned = Layer::turned(print, (x * s, y * s), by / FINE, turn * PI / 180.0);
                sheet.add(&turned, 1.0, s);
            }
            sheet
        };
        let plain = pill(None);
        let marked = [Mark::Copy, Mark::Move, Mark::Not].map(|mark| pill(Some(mark)));
        let wide = marked[0].w;
        let (large, small) = (laid(1.0, wide), laid(SMALLER, wide));
        let mut off = large.clone();
        off.fade();
        let [copy, moving, not] = &marked;
        let (copies, moves) = (Some(DropEffect::Copy), Some(DropEffect::Move));
        let all = [
            (None, false, &large, &plain),
            (moves, false, &large, moving),
            (copies, false, &large, copy),
            (Some(DropEffect::None), false, &off, not),
            (moves, true, &small, moving),
            (copies, true, &small, copy),
        ];
        let at = |part: f32| (part * s).round() as i32;
        let made = all.map(|(answer, makes_way, sheet, pill)| {
            let mut sheet = sheet.clone();
            let y = at(PILL.1) - pill.h as i32 / 2;
            sheet.add(&Layer::flat(pill, at(PILL.0), y), 0.7, s);
            let (corner, image) = sheet.cropped();
            let low = HOLD.1 + if makes_way { LIFT } else { 0.0 };
            DragPicture {
                answer,
                makes_way,
                size: Size::new(image.w as i32, image.h as i32),
                hold: Point::new(at(HOLD.0) - corner.0, at(low) - corner.1),
                rgba: image.rgba,
            }
        });
        made.into()
    }

    /// The page of a file without a picture: its sign and its ending.
    fn page(&self, thing: &Thing, size: Size, letters: &Letters, cancel: &Cancel) -> Image {
        let (w, h) = (size.w as usize, size.h as usize);
        let mut image = Image::new(w, h);
        let whole = [(0.0, 0.0), (w as f32, 0.0), (w as f32, h as f32), (0.0, h as f32)];
        image.lay(&whole, rgb(self.colours.page));
        let ink = rgb(thing.ink);
        let [_, (weight, high)] = heights(self.cell);
        let said = !thing.ending.is_empty() && width::of_text(&thing.ending) <= 6;
        let words = said.then(|| letters.say(&thing.ending, weight, high, cancel)).flatten();
        let words = words.filter(|words| words.w <= w);
        let middle = if words.is_some() { 0.36 } else { 0.5 };
        // the largest there is, so that it is made smaller rather than larger
        if let Some(mask) = thing.kind.sign().mask(Size::new(i32::MAX, i32::MAX)) {
            let side = (h as f32 * 0.28).round();
            let of = Size::new(mask.width.into(), mask.height.into());
            let to = Size::new((side * of.w as f32 / of.h as f32).round() as i32, side as i32);
            let [r, g, b] = ink;
            let rgba: Vec<u8> = mask.bytes.iter().flat_map(|&cover| [r, g, b, cover]).collect();
            let sign = cut::middle(&rgba, of, to);
            let (tw, th) = (to.w as usize, to.h as usize);
            let y = (h as f32 * middle) as usize - th / 2;
            image.blend(&Image { w: tw, h: th, rgba: sign }, (w - tw) / 2, y);
        }
        if let Some(words) = words {
            let base = h as f32 * 0.68 + high as f32 * 0.36;
            write(&mut image, &words, (w as i32 - words.w as i32) / 2, base.round() as i32, ink);
        }
        image
    }
}

/// A print's size and that of its inside, for a print this wide lying: a photo lies, a page
/// stands.
fn print_sizes(wide: f32, lies: bool) -> (Size, Size) {
    let side = |part: f32| (wide * part).round().max(3.0) as i32;
    let size =
        if lies { Size::new(side(1.0), side(0.66)) } else { Size::new(side(0.56), side(0.74)) };
    let rim = (wide / 118.0 * 3.0).round().max(1.0) as i32;
    (size, Size::new((size.w - 2 * rim).max(1), (size.h - 2 * rim).max(1)))
}

/// A rectangle's outline with round corners.
fn plate(x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> Vec<image::Point> {
    rounded(&[(x0, y0, r), (x1, y0, r), (x1, y1, r), (x0, y1, r)])
}

/// A line `thick` pixels wide, its ends round.
fn line(image: &mut Image, from: image::Point, to: image::Point, thick: f32, colour: Rgb) {
    let r = thick / 2.0;
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let long = dx.hypot(dy).max(1e-3);
    let (nx, ny) = (-dy / long * r, dx / long * r);
    // one outline: two that met would leave a seam
    let turn = ny.atan2(nx);
    let half = |(x, y): image::Point, from: f32| {
        (0..=8)
            .map(move |i| (from + i as f32 / 8.0 * PI).sin_cos())
            .map(move |(sin, cos)| (x + cos * r, y + sin * r))
    };
    let outline: Vec<_> = half(from, turn).chain(half(to, turn + PI)).collect();
    image.lay(&outline, colour);
}

/// The sign of what moves, over a video's picture.
fn play(image: &mut Image) {
    let (x, y, r) = (image.w as f32 / 2.0, image.h as f32 / 2.0, image.h as f32 * 0.2);
    let (under, w) = (image.rgba.clone(), image.w);
    image.fill(&[&circle(x, y, r)], f32::MAX, |x, y| {
        let at = (y as usize * w + x as usize) * 4;
        let dark = |k: usize, to: f32| (f32::from(under[at + k]) * 0.25 + to * 0.75).round() as u8;
        [dark(0, 18.0), dark(1, 18.0), dark(2, 22.0)]
    });
    let sign = [(x - r * 0.32, y - r * 0.5), (x + r * 0.55, y), (x - r * 0.32, y + r * 0.5)];
    image.lay(&sign, [240, 240, 244]);
}

/// Writes `words` from column `x` on, their feet on the row `base`.
fn write(image: &mut Image, words: &Words, x: i32, base: i32, ink: Rgb) {
    let y = base - words.base as i32;
    let [r, g, b] = ink;
    let rgba = words.cover.iter().flat_map(|&cover| [r, g, b, cover]).collect();
    let (x, y) = (x.max(0) as usize, y.max(0) as usize);
    image.blend(&Image { w: words.w, h: words.h, rgba }, x, y);
}

/// The words in a bar with round ends, after the sign of what letting go does.
fn pill(words: &Words, mark: Option<Mark>, colours: &Colours, s: f32) -> Image {
    let h = (26.0 * s).round();
    let left = ((if mark.is_some() { 33.0 } else { 11.0 }) * s).round();
    let w = (left + words.w as f32 + 12.0 * s).round();
    let mut image = Image::new(w as usize, h as usize);
    let edge = s.round().max(1.0);
    let (r, ground) = (h / 2.0, rgb(colours.ground));
    line(&mut image, (r, r), (w - r, r), h, rgb(colours.ground.mix(colours.title, 0.28)));
    line(&mut image, (r, r), (w - r, r), h - 2.0 * edge, ground);
    if let Some(mark) = mark {
        let (x, r) = (13.0 * s, 9.0 * s);
        image.lay(
            &circle(x, h / 2.0, r),
            rgb(if mark == Mark::Not { colours.refuses } else { colours.does }),
        );
        let r = r * 0.95;
        let at = |dx: f32, dy: f32| (x + dx * r, h / 2.0 + dy * r);
        let lines = match mark {
            Mark::Copy => vec![(at(-0.45, 0.0), at(0.45, 0.0)), (at(0.0, -0.45), at(0.0, 0.45))],
            Mark::Move => vec![
                (at(-0.48, 0.0), at(0.48, 0.0)),
                (at(0.1, -0.4), at(0.5, 0.0)),
                (at(0.1, 0.4), at(0.5, 0.0)),
            ],
            Mark::Not => {
                vec![(at(-0.36, -0.36), at(0.36, 0.36)), (at(0.36, -0.36), at(-0.36, 0.36))]
            }
        };
        for (from, to) in lines {
            line(&mut image, from, to, (r * 0.24).max(1.0), ground);
        }
    }
    let base = (h / 2.0 + LETTERS * s * 0.35).round() as i32;
    write(&mut image, words, left as i32, base, rgb(colours.title));
    image
}

/// Pixels as they are put together: colours multiplied by how much they cover, 0 to 255.
#[derive(Clone)]
struct Layer {
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    pixels: Vec<[f32; 4]>,
}

fn over(under: &mut [f32; 4], pixel: [f32; 4]) {
    let left = 1.0 - pixel[3] / 255.0;
    for (under, pixel) in under.iter_mut().zip(pixel) {
        *under = *under * left + pixel;
    }
}

impl Layer {
    fn new(w: usize, h: usize) -> Self {
        Self { x: 0, y: 0, w, h, pixels: vec![[0.0; 4]; w * h] }
    }

    fn flat(image: &Image, x: i32, y: i32) -> Self {
        let pixels = image.rgba.as_chunks::<4>().0.iter().map(|&pixel| covering(pixel)).collect();
        Self { x, y, w: image.w, h: image.h, pixels }
    }

    /// `image` `scale` times as large, its middle at `(cx, cy)`, turned by `turn` to the right.
    fn turned(image: &Image, (cx, cy): (f32, f32), scale: f32, turn: f32) -> Self {
        let (sin, cos) = turn.sin_cos();
        let (w, h) = (image.w as f32 * scale / 2.0, image.h as f32 * scale / 2.0);
        let (rx, ry) = (w * cos.abs() + h * sin.abs(), w * sin.abs() + h * cos.abs());
        let (x, y) = ((cx - rx).floor() - 1.0, (cy - ry).floor() - 1.0);
        let wide = ((cx + rx).ceil() + 1.0 - x) as usize;
        let high = ((cy + ry).ceil() + 1.0 - y) as usize;
        let fine = (1.0 / scale).ceil().max(2.0) as usize;
        let steps = || (0..fine).map(|n| (n as f32 + 0.5) / fine as f32);
        let share = 1.0 / (fine * fine) as f32;
        let mut layer = Self { x: x as i32, y: y as i32, ..Self::new(wide, high) };
        for (at, pixel) in layer.pixels.iter_mut().enumerate() {
            for (sx, sy) in steps().flat_map(|sy| steps().map(move |sx| (sx, sy))) {
                let dx = x + (at % wide) as f32 + sx - cx;
                let dy = y + (at / wide) as f32 + sy - cy;
                let u = (dx * cos + dy * sin) / scale + image.w as f32 / 2.0;
                let v = (dy * cos - dx * sin) / scale + image.h as f32 / 2.0;
                for (sum, part) in pixel.iter_mut().zip(between(image, u - 0.5, v - 0.5)) {
                    *sum += part * share;
                }
            }
        }
        layer
    }

    /// Lays `layer` on this one, with its shadow under it.
    fn add(&mut self, layer: &Layer, shade: f32, s: f32) {
        let reach = (6.0 * s).round().max(1.0) as usize;
        let pad = 3 * reach;
        let (w, h) = (layer.w + 2 * pad, layer.h + 2 * pad);
        let mut shadow = vec![0.0; w * h];
        for (row, pixels) in layer.pixels.chunks_exact(layer.w).enumerate() {
            let from = (row + pad) * w + pad;
            for (to, pixel) in shadow[from..from + layer.w].iter_mut().zip(pixels) {
                *to = pixel[3];
            }
        }
        for _ in 0..3 {
            blur(&mut shadow, w, reach);
        }
        let dark = shadow.iter().map(|cover| [0.0, 0.0, 0.0, cover * 0.55 * shade]);
        let drop = (3.0 * s).round() as i32;
        self.lay(layer.x - pad as i32, layer.y - pad as i32 + drop, w, dark);
        self.lay(layer.x, layer.y, layer.w, layer.pixels.iter().copied());
    }

    fn lay(&mut self, x: i32, y: i32, wide: usize, pixels: impl Iterator<Item = [f32; 4]>) {
        for (at, pixel) in pixels.enumerate() {
            let (x, y) = (x + (at % wide) as i32, y + (at / wide) as i32);
            let inside = (0..self.w as i32).contains(&x) && (0..self.h as i32).contains(&y);
            if inside && pixel[3] > 0.0 {
                over(&mut self.pixels[y as usize * self.w + x as usize], pixel);
            }
        }
    }

    /// Paler and nearly grey: it can't be put here.
    fn fade(&mut self) {
        for pixel in &mut self.pixels {
            let [r, g, b, _] = *pixel;
            let grey = 0.299 * r + 0.587 * g + 0.114 * b;
            for colour in &mut pixel[..3] {
                *colour += (grey - *colour) * 0.55;
            }
            *pixel = pixel.map(|part| part * 0.8);
        }
    }

    /// What of it shows something, and where that begins.
    fn cropped(&self) -> ((i32, i32), Image) {
        let shows = |at: &usize| self.pixels[*at][3] >= 1.0;
        let (mut left, mut right, mut top, mut low) = (self.w, 0, self.h, 0);
        for at in (0..self.pixels.len()).filter(shows) {
            let (x, y) = (at % self.w, at / self.w);
            (left, right) = (left.min(x), right.max(x + 1));
            (top, low) = (top.min(y), low.max(y + 1));
        }
        let (w, h) = (right.saturating_sub(left), low.saturating_sub(top));
        let rows = self.pixels.chunks_exact(self.w).skip(top).take(h);
        let pixels = rows.flat_map(|row| &row[left..right]).flat_map(|&[r, g, b, a]| {
            let plain = |part: f32| (part * 255.0 / a.max(1e-3)).round().min(255.0) as u8;
            [plain(r), plain(g), plain(b), a.round() as u8]
        });
        ((left as i32, top as i32), Image { w, h, rgba: pixels.collect() })
    }
}

fn covering([r, g, b, a]: [u8; 4]) -> [f32; 4] {
    let part = f32::from(a) / 255.0;
    [f32::from(r) * part, f32::from(g) * part, f32::from(b) * part, f32::from(a)]
}

/// The colour at a place between four pixels; nothing beyond the edges.
fn between(image: &Image, x: f32, y: f32) -> [f32; 4] {
    let (left, top) = (x.floor(), y.floor());
    let (fx, fy) = (x - left, y - top);
    let mut sum = [0.0; 4];
    for (dx, dy, part) in [
        (0, 0, (1.0 - fx) * (1.0 - fy)),
        (1, 0, fx * (1.0 - fy)),
        (0, 1, (1.0 - fx) * fy),
        (1, 1, fx * fy),
    ] {
        let (x, y) = (left as i32 + dx, top as i32 + dy);
        if (0..image.w as i32).contains(&x) && (0..image.h as i32).contains(&y) {
            let at = (y as usize * image.w + x as usize) * 4;
            let pixel = [0, 1, 2, 3].map(|k| image.rgba[at + k]);
            for (sum, one) in sum.iter_mut().zip(covering(pixel)) {
                *sum += one * part;
            }
        }
    }
    sum
}

/// Every pixel the mean of those `reach` around it, across and then down.
fn blur(pixels: &mut [f32], w: usize, reach: usize) {
    let h = pixels.len() / w;
    let mut kept = vec![0.0; w.max(h)];
    let mut run = |pixels: &mut [f32], first: usize, step: usize, count: usize| {
        for (n, kept) in kept[..count].iter_mut().enumerate() {
            *kept = pixels[first + n * step];
        }
        let mut sum: f32 = kept[..reach.min(count)].iter().sum();
        for n in 0..count {
            if n + reach < count {
                sum += kept[n + reach];
            }
            if n > reach {
                sum -= kept[n - reach - 1];
            }
            pixels[first + n * step] = sum / (2 * reach + 1) as f32;
        }
    };
    for y in 0..h {
        run(pixels, y * w, 1, w);
    }
    for x in 0..w {
        run(pixels, x, w, h);
    }
}

#[cfg(test)]
mod tests;
