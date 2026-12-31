//! A song: its cover, what it is called and who plays it, and the same bar as a video's.

use qxtui::core::canvas::Canvas;
use qxtui::render::{Shape, TextStyle, width};
use qxtui::terminal::pictures::Colors;
use qxtui::{Color, Point, Rect, Size};

use super::super::bar::{Plan, TALL};
use super::super::blend::{Area, Pixels, paste};
use super::super::loupe::{self, Level};
use super::super::media::{self, Fit, Look};
use super::super::tones::Tones;
use super::{Placed, Setting, Stage};

/// The air around a cover, in cells: its shadow falls there.
const AIR: Size = Size::new(3, 1);
/// A cover of fewer rows shows nothing.
const LEAST: i32 = 4;

/// Where a song's things are.
struct Places {
    cover: Rect,
    /// The rows of its title, who plays it, and what it is from.
    title: Rect,
    artist: i32,
    album: i32,
    bar: Rect,
    plan: Plan,
    /// What else there is to say of it.
    details: Option<Rect>,
    centred: bool,
}

impl Stage {
    fn places(&self, area: Rect, set: &Setting) -> Places {
        let cell = Size::new(set.cell.w.max(1), set.cell.h.max(1));
        let columns = |rows: i32| (rows * cell.h + cell.w / 2) / cell.w;
        let shows_cover = set.colors != Colors::None;
        let aside = area.w >= 60 && area.w * cell.w * 5 > area.h * cell.h * 6;
        if aside {
            let rows = ((area.h + 1) / 2).max(10).min(area.h - 2 * AIR.h).min(20);
            let side = if shows_cover && rows >= LEAST { columns(rows) } else { 0 };
            let gap = if side > 0 { 4 } else { 0 };
            let wide = (area.w - side - gap - 4).min(56);
            let x = area.x + (area.w - side - gap - wide) / 2;
            let y = area.y + ((area.h - rows) / 2).max(0);
            let words = Rect::new(x + side + gap, y, wide, rows.max(0));
            let plan =
                self.planned(Size::new(wide + 2, if rows >= 10 { rows + 2 } else { 6 }), set);
            let spacious = rows >= 10;
            let title = Rect { y: y + i32::from(spacious), h: 1 + i32::from(spacious), ..words };
            let artist = title.bottom() + i32::from(spacious);
            let bar = if plan.tall == TALL { words.bottom() - 4 } else { words.bottom() - 1 };
            let bar = Rect::new(words.x, bar, plan.wide, plan.tall);
            let cover = Rect::new(x, y, side, if side > 0 { rows } else { 0 });
            return Places {
                cover,
                title,
                artist,
                album: artist + 1,
                bar,
                plan,
                details: None,
                centred: false,
            };
        }
        let wide = (area.w - 4).min(56);
        let plan = self.planned(Size::new(wide + 2, area.h), set);
        let words = 3 + i32::from(set.viewer);
        // a free row before the words, before the bar and after it
        let under = words + plan.tall + 3;
        let widest = (area.w - 2 * AIR.w) * cell.w / cell.h;
        let rows = (area.h - under - AIR.h).min(widest).min(16);
        let rows = if shows_cover && rows >= LEAST { rows } else { 0 };
        let all = rows + under;
        let y = if self.top { area.y } else { area.y + ((area.h - all) / 2).max(0) };
        let side = columns(rows);
        let cover = Rect::new(area.x + (area.w - side) / 2, y, side, rows);
        let x = area.x + (area.w - wide) / 2;
        let title = y + rows + i32::from(rows > 0);
        let title = Rect::new(x, title, wide, 1 + i32::from(set.viewer));
        let bar = title.bottom() + 3;
        let bar = Rect::new(area.x + (area.w - plan.wide) / 2, bar, plan.wide, plan.tall);
        let below = bar.bottom() + 1;
        Places {
            cover,
            title,
            artist: title.bottom(),
            album: title.bottom() + 1,
            bar,
            plan,
            details: (area.bottom() > below)
                .then(|| Rect::new(x, below, wide, area.bottom() - below)),
            centred: true,
        }
    }

    /// The cover's pixels with the air around them, and the cells they go to.
    fn cover(&self, look: &Look, area: Rect, set: &Setting) -> Option<(Rect, Rect, Fit)> {
        let cover = self.places(area, set).cover;
        if cover.is_empty() {
            return None;
        }
        let fit = media::fit(look, Size::new(cover.w, cover.h), set.cell, None);
        let picture = Rect::new(
            cover.x + (cover.w - fit.cells.w) / 2,
            cover.y + (cover.h - fit.cells.h) / 2,
            fit.cells.w,
            fit.cells.h,
        );
        let frame = Rect::new(
            picture.x - AIR.w,
            picture.y - AIR.h,
            picture.w + 2 * AIR.w,
            picture.h + 2 * AIR.h,
        );
        let frame = frame.intersect(area);
        let of = |cells: i32, pixels: i32, all: i32| cells * pixels / all.max(1);
        let wide = |cells: i32| of(cells, fit.pixels.w, fit.cells.w);
        let high = |cells: i32| of(cells, fit.pixels.h, fit.cells.h);
        let fit = Fit {
            cells: Size::new(frame.w, frame.h),
            pixels: Size::new(wide(frame.w), high(frame.h)),
            image: fit.image,
            at: Point::new(
                fit.at.x + wide(picture.x - frame.x),
                fit.at.y + high(picture.y - frame.y),
            ),
        };
        Some((picture, frame, fit))
    }

    /// Where a cover of this shape is painted in `area` while only its small picture is there.
    pub(super) fn cover_cells(&self, look: &Look, area: Rect, set: &Setting) -> Option<Rect> {
        self.cover(look, area, set).map(|(picture, ..)| picture)
    }

    /// How a cover of this shape is made for `area`.
    pub fn cover_fit(&self, look: &Look, area: Rect, set: &Setting) -> Option<Fit> {
        self.cover(look, area, set).map(|(.., fit)| fit)
    }

    /// The cells for a title in large letters, where there is room and they can be shown.
    pub fn large_title(&self, area: Rect, set: &Setting) -> Option<Size> {
        let title = self.places(area, set).title;
        (set.colors == Colors::Full && set.viewer && title.h == 2)
            .then_some(Size::new(title.w, title.h))
    }

    /// The picture its bar has to stand on and that picture's pixels, unless it stands on it
    /// already.
    pub fn new_pill(&self, area: Rect, set: &Setting) -> Option<(Pill, Vec<u8>)> {
        let pill = self.pill_for(area, set)?;
        let is_new = self.pill.as_ref().is_none_or(|(_, of)| *of != pill);
        is_new.then(|| (pill, pill.paint(self.small.as_ref())))
    }

    /// What the picture its bar stands on has to be; `None` where the bar is in the frames.
    fn pill_for(&self, area: Rect, set: &Setting) -> Option<Pill> {
        let (bar, under) = if self.is_song() {
            (self.places(area, set).bar, None)
        } else if self.fit.is_some() || self.has_yet_to_draw() {
            return None;
        } else {
            let Placed { bar, picture, .. } = self.place(area, set);
            (bar, self.small.as_ref().map(|_| picture))
        };
        let Size { w, h } = set.cell;
        let on = under.filter(|under| !under.intersect(bar).is_empty()).map(|under| {
            Rect::new((under.x - bar.x) * w, (under.y - bar.y) * h, under.w * w, under.h * h)
        });
        let size = Size::new(bar.w * w, bar.h * h);
        (set.colors != Colors::None && !bar.is_empty()).then_some(Pill {
            size,
            body: set.tones.body,
            on,
        })
    }

    pub(super) fn paint_song(&mut self, canvas: &mut Canvas<'_>, area: Rect, set: &Setting) {
        let places = self.places(area, set);
        let Places { cover, bar, ref plan, .. } = places;
        let look = self.look.unwrap_or(SQUARE);
        if let Some(picture) = self.picture.as_ref().filter(|_| !cover.is_empty())
            && let Some((small, frame, _)) = self.cover(&look, area, set)
        {
            let at = if self.fit.is_some() { frame } else { small };
            canvas.picture(at, picture.id(), area, set.ground);
        }
        self.paint_words(canvas, &places, set);
        if let (Some((picture, _)), false) = (&self.pill, bar.is_empty()) {
            canvas.picture(bar, picture.id(), area, set.ground);
        } else {
            canvas.fill_rect(bar, set.tones.body);
        }
        self.placed = Placed { picture: cover, frame: Rect::default(), bar, plan: plan.clone() };
        if let Some((at, _)) = self.bubble(&self.placed, set) {
            canvas.shape(Shape {
                area: at,
                radius: u8::MAX,
                fill: set.tones.body,
                stands: Some(set.tones.body),
                ..Shape::default()
            });
            canvas.fill_rect(at, set.tones.body);
        }
        self.paint_bar(canvas, set);
    }

    fn paint_words(&self, canvas: &mut Canvas<'_>, places: &Places, set: &Setting) {
        let Some(info) = &self.info else { return };
        let Places { title, .. } = *places;
        let text = TextStyle { fg: set.tones.text, bg: set.ground, bold: false };
        let dim = TextStyle { fg: set.tones.dim, ..text };
        let mut line = |y: i32, words: &str, style: TextStyle| {
            let spare = (title.w - width::of_text(words)).max(0);
            let x = title.x + if places.centred { spare / 2 } else { 0 };
            canvas.text_fit(x, y, title.w, words, style);
        };
        let detail = |name: &str| {
            let found = info.details.iter().find(|(of, _)| *of == name);
            found.map(|(_, value)| value.as_str())
        };
        // of a date only the year belongs here
        let year = detail("Year").map(|year| year.split('-').next().unwrap_or(year));
        let from: Vec<&str> = info.album.as_deref().into_iter().chain(year).collect();
        if info.artist.is_none() && from.is_empty() && places.details.is_none() {
            line(places.artist, detail("Sound").unwrap_or_default(), dim);
        } else {
            line(places.artist, info.artist.as_deref().unwrap_or_default(), text);
            line(places.album, &from.join("  ·  "), dim);
        }
        if let Some(rows) = places.details {
            let rest = [detail("Track"), detail("Genre"), detail("Format"), detail("Sound")];
            let names = ["Track", "", "", ""];
            let said = names.iter().zip(rest).filter_map(|(name, value)| {
                Some(format!("{name} {}", value?).trim_start().to_owned())
            });
            for (y, said) in (rows.y..rows.bottom()).zip(said) {
                line(y, &said, dim);
            }
        }
        if let Some((picture, size)) = &self.lettering {
            let x = title.x + if places.centred { (title.w - size.w) / 2 } else { 0 };
            let at = Rect::new(x, title.y, size.w, size.h);
            canvas.picture(at, picture.id(), title, set.ground);
        } else {
            let name = info.title.as_deref().unwrap_or_default();
            line(title.bottom() - 1, name, TextStyle { bold: true, ..text });
        }
    }
}

/// The shape of a cover that is drawn, not found.
pub const SQUARE: Look = Look { width: 1.0, height: 1.0, rate: None, tiles: None };

/// Rounds a cover's corners and gives it its shadow.
pub fn finish(bytes: &mut [u8], fit: &Fit, cell: Size) {
    let part = fit.pixels.w as f32 / (fit.cells.w * cell.w).max(1) as f32;
    let (x, y) = (fit.at.x as f32, fit.at.y as f32);
    let shape: Area = [x, y, x + fit.image.w as f32, y + fit.image.h as f32];
    let mut whole = Pixels { bytes, size: fit.pixels };
    whole.round(shape, 14.0 * part);
    let low = 6.0 * part;
    let below = [shape[0], shape[1] + low, shape[2], shape[3] + low];
    whole.shade(below, 14.0 * part, 18.0 * part, 0.55, true);
}

/// The body of a bar that is a picture of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pill {
    pub size: Size,
    pub body: Color,
    /// The small picture it floats on, in pixels from its own corner. A cell shows one picture:
    /// what is beside the round ends has to be in this one.
    pub on: Option<Rect>,
}

impl Pill {
    fn paint(&self, small: Option<&Level>) -> Vec<u8> {
        let Size { w, h } = self.size;
        let mut bytes = vec![0; w as usize * h as usize * 4];
        if let (Some(on), Some(small)) = (self.on, small) {
            let along = |at: i32, from: i32, side: i32, of: i32| {
                ((at - from) as f32 + 0.5) / side as f32 * of as f32
            };
            for (n, pixel) in bytes.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (n as i32 % w, n as i32 / w);
                let at = [along(x, on.x, on.w, small.size.w), along(y, on.y, on.h, small.size.h)];
                loupe::sample(small, at, pixel);
            }
        }
        let mut whole = Pixels { bytes: &mut bytes, size: self.size };
        whole.lay([0.0, 0.0, w as f32, h as f32], f32::MAX, self.body, 1.0);
        bytes
    }
}

/// A record in the theme's colours, for a song that brings no cover.
pub fn drawn_cover(fit: &Fit, tones: &Tones) -> Vec<u8> {
    let black = Color::rgb(0, 0, 0);
    let (light, deep) = (tones.accent.mix(black, 0.25), tones.accent.mix(black, 0.68));
    let vinyl = tones.stage.mix(black, 0.45);
    let size = fit.image;
    let side = size.w.min(size.h).max(1) as f32;
    let middle = [size.w as f32 / 2.0, size.h as f32 / 2.0];
    let mut tile = Vec::with_capacity(size.w as usize * size.h as usize * 4);
    for y in 0..size.h {
        for x in 0..size.w {
            let at = [x as f32 + 0.5, y as f32 + 0.5];
            let across = (at[0] / size.w as f32 + at[1] / size.h as f32) / 2.0;
            let ground = light.mix(deep, across);
            let away = [at[0] - middle[0], at[1] - middle[1]];
            let far = away[0].hypot(away[1]);
            let within = |radius: f32| (radius * side - far + 0.5).clamp(0.0, 1.0);
            // the light on a record lies in two beams across it
            let angle = away[1].atan2(away[0]) * 2.0 + 1.1;
            let shine = angle.cos().max(0.0).powi(6) * 0.16;
            let groove = (far / side * 150.0).sin() * 0.025;
            let disc = vinyl.mix(tones.text, (0.05 + shine + groove).clamp(0.0, 1.0));
            let color = ground
                .mix(black, 0.35 * within(0.415))
                .mix(disc, within(0.395))
                .mix(tones.accent, within(0.145))
                .mix(tones.on_accent, within(0.022));
            tile.extend([color.r(), color.g(), color.b(), 255]);
        }
    }
    let mut bytes = vec![0; fit.pixels.w as usize * fit.pixels.h as usize * 4];
    let mut whole = Pixels { bytes: &mut bytes, size: fit.pixels };
    paste(&mut whole, [fit.at.x, fit.at.y], &tile, size, 1.0);
    bytes
}
