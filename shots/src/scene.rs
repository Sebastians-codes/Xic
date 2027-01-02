//! The picture with all that was done to it, at any size. What is shown while one works and what is
//! saved in the end come from here alike, so that they are the same. Pure.

use std::collections::HashMap;
use std::sync::Arc;

use crate::base::{Base, Care};
use crate::draw::{Ink, Sheet, from_box, from_oval, smooth};
use crate::history::Doc;
use crate::layers::{Fill, Kind, Layer, Placed};
use crate::letters::Letters;
use crate::marks::{Mark, What, disc, lens, letters, times};
use crate::mask::{Baked, Held, Stroke, part};
use crate::mix::{Blend, laid, toward};
use crate::pixels::{Pixels, Rgb, over};
use crate::tune::{Knob, Tuner};
use crate::veil::Veil;
use crate::view::{Area, At, View, ordered, sides};

/// What a marker lets through.
const MARKER: f32 = 0.42;
/// How many times as wide as a pen it is.
const BROAD: f32 = 4.0;
/// How dark it gets around a spot.
const DUSK: f32 = 0.62;

/// What there is to be seen: a picture that lies as `doc` has it, and what was done to it.
#[derive(Clone, Copy)]
pub struct Scene<'a> {
    pub base: &'a Base,
    pub doc: &'a Doc,
    pub fonts: Option<&'a Letters>,
}

/// What can be read on a colour.
pub fn readable([r, g, b]: Rgb) -> Rgb {
    let light = f32::from(r) * 0.3 + f32::from(g) * 0.59 + f32::from(b) * 0.11;
    if light > 150.0 { [22, 22, 26] } else { [255, 255, 255] }
}

impl Scene<'_> {
    /// The piece that is kept.
    pub fn kept(&self) -> Area {
        kept(self.base.area(), self.doc.cut)
    }

    /// What is below all that is drawn, where the picture itself lies in the sheet already: what is
    /// to be hidden is gone first, so that nothing that comes later can bring it back.
    pub fn finish_ground(&self, sheet: &mut Sheet<'_>, view: View) {
        for mark in self.doc.hidden() {
            if let What::Blur(area) = mark.what
                && let Some(veil) = Veil::of(self.base, area)
            {
                veil.lay(sheet, view, mark.is_other);
            }
        }
        if let Some(tuner) = Tuner::new(self.doc.tune) {
            tuner.lay(sheet, self.kept().map(|at| view.shown(at)));
        }
    }

    fn ground(&self, sheet: &mut Sheet<'_>, view: View, care: Care) {
        self.base.lay(sheet, view, care);
        self.finish_ground(sheet, view);
    }

    /// The picture with all its layers, on a sheet with nothing on it.
    pub fn lay_all(&self, sheet: &mut Sheet<'_>, view: View, care: Care) {
        self.lay_until(self.doc.layers.len(), sheet, view, care);
    }

    /// Those below the `end`th.
    fn lay_until(&self, end: usize, sheet: &mut Sheet<'_>, view: View, care: Care) {
        let mut kept = Kept::default();
        (0..end).for_each(|nth| self.lay_layer(nth, sheet, (view, care), None, &mut kept));
    }

    /// Lays one over what is there. `photo` is the picture itself as it is to be laid, where somebody
    /// has that.
    pub fn lay_layer(
        &self,
        nth: usize,
        sheet: &mut Sheet<'_>,
        (view, care): (View, Care),
        photo: Option<&[u32]>,
        kept: &mut Kept,
    ) {
        let layer = &self.doc.layers[nth];
        // what hides did so in each picture already
        if !layer.is_seen || layer.hides() {
            return;
        }
        let (w, h, is_plain) = (sheet.w, sheet.h, layer.is_plain());
        match &layer.kind {
            Kind::Mark(mark) if is_plain && !layer.is_change() => {
                return self.lay_mark(sheet, (nth, mark), view, care);
            }
            Kind::Photo
                if is_plain && !self.doc.layers[..nth].iter().any(|below| below.is_seen) =>
            {
                return match photo {
                    Some(photo) => sheet.of.copy_from_slice(photo),
                    None => self.ground(sheet, view, care),
                };
            }
            _ => {}
        }
        let mut own = if layer.is_change() { sheet.of.to_vec() } else { vec![0; w * h] };
        let of = &mut Sheet { w, h, of: &mut own };
        match &layer.kind {
            Kind::Photo => match photo {
                Some(photo) => of.of.copy_from_slice(photo),
                None => self.ground(of, view, care),
            },
            Kind::Placed(placed) => self.lay_placed(of, placed, view, care),
            Kind::Mark(Mark { what: What::Spot(_), .. }) => {
                // one dark is enough for all of them
                let is_spot = |layer: &Layer| {
                    layer.is_seen
                        && matches!(&layer.kind, Kind::Mark(Mark { what: What::Spot(_), .. }))
                };
                if self.doc.layers[..nth].iter().any(is_spot) {
                    return;
                }
                self.dim(of, view);
            }
            Kind::Mark(mark) => self.lay_mark(of, (nth, mark), view, care),
            Kind::Paint(strokes) => self.lay_paint(of, (nth, strokes), view, care, kept),
            Kind::Fill(fill) => lay_fill(of, *fill, view, self.base.area()),
            Kind::Light(tune) => {
                if let Some(tuner) = Tuner::new(*tune) {
                    tuner.lay(of, self.kept().map(|at| view.shown(at)));
                }
            }
            Kind::Filter(filter, set) => filter.lay(*set, of, view, self.base.area()),
        }
        let cover = layer.has_mask().map(|mask| {
            let baked = kept.masks.entry(layer.id).or_default();
            mask.cover([w, h], view, baked)
        });
        let much = (i32::from(layer.much.clamp(0, 100)) * 255 / 100) as u8;
        let takes_place = layer.is_change() && layer.blend == Blend::Normal;
        sheet.in_rows(|first, pixels| {
            let from = first * w;
            for (nth, pixel) in pixels.iter_mut().enumerate() {
                let much = cover.as_ref().map_or(much, |cover| part(cover[from + nth], much));
                let top = own[from + nth];
                *pixel = match takes_place {
                    true => toward(*pixel, top, much),
                    false => laid(*pixel, top, much, layer.blend),
                };
            }
        });
    }

    /// Another picture, in its own light and with what is to be hidden gone from it too.
    fn lay_placed(&self, sheet: &mut Sheet<'_>, placed: &Placed, view: View, care: Care) {
        placed.lay(sheet, view, care);
        // all of it, also what its mask hides: nobody is to find anything there either
        let around = placed.reach();
        let side = |side: usize, most: fn(f32, f32) -> f32| {
            around.iter().map(|at| at[side]).reduce(most).unwrap_or_default()
        };
        let [a, b] =
            [[side(0, f32::min), side(1, f32::min)], [side(0, f32::max), side(1, f32::max)]];
        for mark in self.doc.hidden() {
            let area @ [from, to] = mark.area().map(|at| at.map(f32::round));
            let is_beside = (0..2).any(|side| from[side] >= b[side] || to[side] <= a[side]);
            let [w, h] = sides(area);
            if is_beside || w < 1.0 || h < 1.0 {
                continue;
            }
            // from so many pixels wherever one looks, so that the same is left of it in the file
            let scale = (1400.0 / w.max(h)).min(1.0);
            let mut of = Pixels::clear((w * scale).ceil() as usize, (h * scale).ceil() as usize);
            let mut small = Sheet { w: of.w, h: of.h, of: &mut of.of };
            placed.lay(&mut small, View { scale, at: from }, Care::Quick);
            Veil::of_all(&of, area).lay(sheet, view, mark.is_other);
        }
        if let Some(tuner) = Tuner::new(placed.tune) {
            tuner.lay(sheet, [a, b].map(|at| view.shown(at)));
        }
    }

    /// What was painted, one stroke after the other.
    fn lay_paint(
        &self,
        sheet: &mut Sheet<'_>,
        (nth, strokes): (usize, &[Held<Stroke>]),
        view: View,
        care: Care,
        kept: &mut Kept,
    ) {
        let id = self.doc.layers[nth].id;
        // what takes its colours from below is another as soon as that is
        let below = strokes.iter().any(|stroke| stroke.takes.is_some()).then(|| {
            let layers = self.doc.layers[..nth].to_vec();
            Doc { layers, ..self.doc.clone() }
        });
        let by = (view, [sheet.w, sheet.h], care, below);
        let done = match kept.paint.get(&id) {
            Some(was) if was.by == by && strokes.get(..was.of.len()) == Some(was.of.as_slice()) => {
                sheet.of.copy_from_slice(&was.sheet);
                was.of.len()
            }
            _ => 0,
        };
        for (at, stroke) in strokes.iter().enumerate().skip(done) {
            if at > done && at + 1 == strokes.len() {
                let (of, sheet) = (strokes[..at].to_vec(), sheet.of.to_vec());
                kept.paint.insert(id, Painted { by: by.clone(), of, sheet });
            }
            self.lay_stroke(sheet, (nth, stroke), view, care);
        }
    }

    fn lay_stroke(
        &self,
        sheet: &mut Sheet<'_>,
        (nth, stroke): (usize, &Stroke),
        view: View,
        care: Care,
    ) {
        let Some(cover) = stroke.cover([sheet.w, sheet.h], view) else { return };
        let (w, h) = (cover.w, cover.h);
        let taken = stroke.takes.map(|by| {
            let mut of = vec![0; w * h];
            let at = view.place(cover.at.map(|v| v as f32));
            let view = View { at: [at[0] + by[0], at[1] + by[1]], ..view };
            self.lay_until(nth, &mut Sheet { w, h, of: &mut of }, view, care);
            of
        });
        for row in 0..h {
            let line = &mut sheet.of[(cover.at[1] + row) * sheet.w + cover.at[0]..][..w];
            for (x, (pixel, much)) in line.iter_mut().zip(&cover.of[row * w..][..w]).enumerate() {
                if *much == 0 {
                    continue;
                }
                if stroke.erases {
                    let alpha = u32::from(part((*pixel >> 24) as u8, 255 - much));
                    *pixel = *pixel & 0x00ff_ffff | alpha << 24;
                    continue;
                }
                *pixel = match &taken {
                    Some(taken) => laid(*pixel, taken[row * w + x], *much, Blend::Normal),
                    None => {
                        over(pixel, stroke.color, f32::from(*much) / 255.0);
                        continue;
                    }
                };
            }
        }
    }

    /// How far beside something what is made of it depends on, in pixels of the picture.
    pub fn reach(&self) -> f32 {
        let reach = |layer: &Layer| match layer.kind {
            Kind::Filter(filter, set) if layer.is_seen => filter.reach(set, self.base.area()),
            _ => 0.0,
        };
        self.doc.layers.iter().map(reach).sum()
    }

    /// Takes light from all that is in no spot.
    fn dim(&self, sheet: &mut Sheet<'_>, view: View) {
        let spot = |mark: &Mark| match mark.what {
            What::Spot(area) => Some((ordered(area).map(|at| view.shown(at)), mark.is_other)),
            _ => None,
        };
        let spots: Vec<(Area, bool)> = self.doc.spots().filter_map(spot).collect();
        let (w, round) = (sheet.w, 10.0 * view.scale);
        sheet.in_rows(|first, part| {
            for (nth, pixel) in part.iter_mut().enumerate() {
                let at = [nth % w, first + nth / w].map(|v| v as f32 + 0.5);
                let far = |(area, is_round): &(Area, bool)| match is_round {
                    true => from_oval(at, *area),
                    false => from_box(at, *area, round),
                };
                let nearest = spots.iter().map(far).fold(f32::MAX, f32::min);
                let out = (0.5 + nearest).clamp(0.0, 1.0);
                if out > 0.0 && *pixel >> 24 > 0 {
                    over(pixel, [0, 0, 0], DUSK * out);
                }
            }
        });
    }

    fn lay_mark(&self, sheet: &mut Sheet<'_>, (nth, mark): (usize, &Mark), view: View, care: Care) {
        let wide = mark.wide * view.scale;
        let shadow = (1.5 + mark.wide * 0.6) * view.scale;
        let ink = Ink { color: mark.color, cover: 1.0, shadow };
        let area = |area: &Area| ordered(*area).map(|at| view.shown(at));
        match &mark.what {
            What::Blur(_) | What::Spot(_) => {}
            What::Arrow(ends) => {
                sheet.arrow(ends.map(|at| view.shown(at)), wide, mark.is_other, ink);
            }
            What::Line(ends) => {
                let ends = ends.map(|at| view.shown(at));
                match mark.is_other {
                    true => sheet.dashes(ends, wide, ink),
                    false => sheet.line(&ends, wide, ink),
                }
            }
            What::Box(of) => sheet.frame(area(of), (wide, wide * 1.2), mark.is_other, ink),
            What::Oval(of) => sheet.oval(area(of), wide, mark.is_other, ink),
            What::Pen { way, is_marker } => {
                let way: Vec<At> = smooth(way).into_iter().map(|at| view.shown(at)).collect();
                match is_marker {
                    true => {
                        let ink = Ink { color: mark.color, cover: MARKER, shadow: 0.0 };
                        sheet.line(&way, wide * BROAD, ink);
                    }
                    false => sheet.line(&way, wide, ink),
                }
            }
            What::Text { at, says, .. } => {
                let Some(fonts) = self.fonts else { return };
                let high = letters(mark.wide) * view.scale;
                let mut inked = (mark.color, shadow * 0.7);
                if mark.is_other {
                    let [a, b] = mark.area().map(|at| view.shown(at));
                    let [x, y] = [high * 0.34, high * 0.10];
                    let plate = [[a[0] - x, a[1] - y], [b[0] + x, b[1] + y]];
                    sheet.frame(plate, (0.0, high * 0.26), true, ink);
                    inked = (readable(mark.color), 0.0);
                }
                fonts.lay(sheet, (says, high), view.shown(*at), inked);
            }
            What::Number(at, nth) => self.lay_number(sheet, mark, (view.shown(*at), *nth), view),
            What::Zoom { from, to } => {
                self.lay_lens(sheet, (nth, mark), [*from, *to], view, care);
            }
        }
    }

    fn lay_number(&self, sheet: &mut Sheet<'_>, mark: &Mark, (at, nth): (At, u32), view: View) {
        let round = disc(mark.wide) * view.scale;
        let shadow = (2.0 + mark.wide * 0.7) * view.scale;
        let far = |from: At| (from[0] - at[0]).hypot(from[1] - at[1]) - round;
        let area = [at.map(|v| v - round), at.map(|v| v + round)];
        let [plate, rim] = match mark.is_other {
            true => [readable(mark.color), mark.color],
            false => [mark.color, readable(mark.color)],
        };
        sheet.shape(area, Ink { color: plate, cover: 1.0, shadow }, far);
        let fine = round * 0.13;
        sheet.shape(area, Ink::plain(rim), |from| (far(from) + fine).abs() - fine / 2.0);
        let Some(fonts) = self.fonts else { return };
        let says = nth.to_string();
        let high = round * [1.55, 1.2, 0.95][(says.len() - 1).min(2)];
        let [wide, tall] = fonts.room(&says, high);
        fonts.lay(sheet, (&says, high), [at[0] - wide / 2.0, at[1] - tall / 2.0], (rim, 0.0));
    }

    /// What lies at the first place, larger and round at the second: all that is below it, with what
    /// is hidden in it.
    fn lay_lens(
        &self,
        sheet: &mut Sheet<'_>,
        (nth, mark): (usize, &Mark),
        [from, to]: [At; 2],
        view: View,
        care: Care,
    ) {
        let (times, round) = (times(mark.is_other), lens(mark.wide));
        let shown = round * view.scale;
        let [eye, at] = [from, to].map(|at| view.shown(at));
        let far = |middle: At| move |from: At| (from[0] - middle[0]).hypot(from[1] - middle[1]);
        let about = |at: At, by: f32| [at.map(|v| v - by), at.map(|v| v + by)];
        let rim = (mark.wide * 0.7).max(1.5) * view.scale;
        let shadow = (4.0 + mark.wide) * view.scale;
        // where it is not right above what it shows, one sees what that is
        let small = shown / times;
        let apart = far(eye)(at);
        if apart > shown - small {
            let ink = Ink { color: mark.color, cover: 1.0, shadow: shadow * 0.4 };
            let [x, y] = [0, 1].map(|side| (at[side] - eye[side]) / apart);
            if apart > shown + small {
                let ends = [
                    [eye[0] + x * small, eye[1] + y * small],
                    [at[0] - x * shown, at[1] - y * shown],
                ];
                sheet.line(&ends, rim * 0.6, ink);
            }
            let edge = far(eye);
            sheet.shape(about(eye, small), ink, |at| (edge(at) - small).abs() - rim * 0.3);
        }
        let ink = Ink { color: mark.color, cover: 1.0, shadow };
        let edge = far(at);
        sheet.shape(about(at, shown), ink, |at| edge(at) - shown);
        // no more of it than is in sight
        let Some([a, b]) = sheet.touched(about(at, shown), 0.0) else { return };
        let [w, h] = [b[0] - a[0], b[1] - a[1]];
        let mut of = vec![0; w * h];
        let near = View { scale: view.scale * times, at: [0.0; 2] };
        let begin = [0, 1].map(|side| from[side] - (at[side] - a[side] as f32) / near.scale);
        // those of the picture are not to be seen one by one where the picture itself is not
        let care = if near.scale >= 2.0 && view.scale < 2.0 { Care::Done } else { care };
        self.lay_until(nth, &mut Sheet { w, h, of: &mut of }, View { at: begin, ..near }, care);
        for (row, pixels) in of.chunks_exact(w).enumerate() {
            let line = &mut sheet.of[(a[1] + row) * sheet.w + a[0]..][..w];
            for (column, (pixel, from)) in line.iter_mut().zip(pixels).enumerate() {
                let place = [a[0] + column, a[1] + row].map(|v| v as f32 + 0.5);
                let seen = (0.5 - (edge(place) - shown + rim)).clamp(0.0, 1.0);
                let [_, r, g, b] = from.to_be_bytes();
                // outside the picture it is dark and not clear
                over(pixel, [r, g, b], seen);
            }
        }
    }

    /// Has the picture stand on its ground, if it has one.
    pub fn lay_stand(&self, sheet: &mut Sheet<'_>, view: View) {
        if let Some(stand) = self.doc.stand {
            stand.lay(sheet, self.kept(), view, self.base.small());
        }
    }
}

/// Parts of layers that stay as they are while one works on them.
#[derive(Default)]
pub struct Kept {
    masks: HashMap<u32, Option<Baked>>,
    paint: HashMap<u32, Painted>,
}

impl Kept {
    /// Lets go of what belongs to layers that are no more.
    pub fn tidy(&mut self, doc: &Doc) {
        let is_there = |id: &u32| doc.layers.iter().any(|layer| layer.id == *id);
        self.masks.retain(|id, _| is_there(id));
        self.paint.retain(|id, _| is_there(id));
    }
}

struct Painted {
    by: (View, [usize; 2], Care, Option<Doc>),
    of: Vec<Held<Stroke>>,
    sheet: Vec<u32>,
}

fn lay_fill(sheet: &mut Sheet<'_>, fill: Fill, view: View, all: Area) {
    let w = sheet.w;
    let [a, b] = all.map(|at| view.shown(at));
    sheet.in_rows(|first, part| {
        for (nth, pixel) in part.iter_mut().enumerate() {
            let at = [nth % w, first + nth / w].map(|v| v as f32 + 0.5);
            if (0..2).any(|side| at[side] < a[side] || at[side] > b[side]) {
                continue;
            }
            *pixel = match fill {
                Fill::Plain([r, g, b]) => u32::from_be_bytes([255, r, g, b]),
                Fill::Fade([from, to], [one, other], is_clear) => {
                    let along = [to[0] - from[0], to[1] - from[1]];
                    let long = (along[0] * along[0] + along[1] * along[1]).max(0.01);
                    let at = view.place(at);
                    let way = (at[0] - from[0]) * along[0] + (at[1] - from[1]) * along[1];
                    let way = (way / long).clamp(0.0, 1.0);
                    let other = if is_clear { one } else { other };
                    let [r, g, b] = [0, 1, 2].map(|nth| {
                        let (a, b) = (f32::from(one[nth]), f32::from(other[nth]));
                        (a + (b - a) * way + 0.5) as u8
                    });
                    let alpha = if is_clear { 255.0 * (1.0 - way) } else { 255.0 };
                    u32::from_be_bytes([(alpha + 0.5) as u8, r, g, b])
                }
            };
        }
    });
}

/// What comes of some layers by themselves, as one picture that lies where they did. `None` where
/// nothing is seen of them.
pub fn merged(
    base: &Base,
    doc: &Doc,
    fonts: Option<&Letters>,
    which: &[usize],
) -> Option<(Arc<Base>, At)> {
    let over = made_over(base, doc);
    let base = over.as_ref().unwrap_or(base);
    let scene = Scene { base, doc, fonts };
    let all = base.area()[1];
    // what reaches out of the picture is kept too, but not without end
    let area = which.iter().filter_map(|nth| doc.layers[*nth].area()).fold(
        [[0.0; 2], all],
        |[a, b], [c, d]| {
            [0, 1].map(|end| {
                [0, 1].map(|side| match end {
                    0 => a[side].min(c[side].floor() - 8.0).max(-all[side] / 2.0).floor(),
                    _ => b[side].max(d[side].ceil() + 8.0).min(all[side] * 1.5).ceil(),
                })
            })
        },
    );
    let [w, h] = sides(area).map(|side| side as usize);
    let mut out = Pixels::clear(w, h);
    let (view, mut kept) = (View { scale: 1.0, at: area[0] }, Kept::default());
    for nth in which {
        let sheet = &mut Sheet { w, h, of: &mut out.of };
        scene.lay_layer(*nth, sheet, (view, Care::Done), None, &mut kept);
    }
    // no more of it than there is something on
    let rows: Vec<bool> =
        out.of.chunks_exact(w).map(|row| row.iter().any(|pixel| pixel >> 24 > 0)).collect();
    let (top, foot) = (rows.iter().position(|has| *has)?, rows.iter().rposition(|has| *has)? + 1);
    let has = |x: usize| (top..foot).any(|y| out.of[y * w + x] >> 24 > 0);
    let (left, right) = ((0..w).find(|x| has(*x))?, (0..w).rfind(|x| has(*x))? + 1);
    let of = (top..foot).flat_map(|y| out.of[y * w + left..y * w + right].iter().copied());
    let piece = Pixels { w: right - left, h: foot - top, of: of.collect() };
    let middle = [(left + right) as f32 / 2.0 + area[0][0], (top + foot) as f32 / 2.0 + area[0][1]];
    Some((Arc::new(Base::new(piece)), middle))
}

/// The piece that is kept of a picture that is `all`, on whole pixels and in it.
pub fn kept(all: Area, cut: Option<Area>) -> Area {
    let Some(cut) = cut else { return all };
    let [a, b] =
        ordered(cut).map(|at| [0, 1].map(|side| at[side].round().clamp(0.0, all[1][side])));
    // never nothing
    let a = [0, 1].map(|side| a[side].min(all[1][side] - 1.0));
    [a, [0, 1].map(|side| b[side].max(a[side] + 1.0))]
}

/// All that comes of a picture `of` that size, with the ground it stands on.
pub fn outer(of: At, doc: &Doc) -> Area {
    let kept = kept([[0.0; 2], doc.shape.size(of)], doc.cut);
    doc.stand.map_or(kept, |stand| stand.outer(kept))
}

/// How many pixels what comes of it has.
pub fn result(of: At, doc: &Doc) -> [usize; 2] {
    let part = f32::from(doc.size) / 100.0;
    sides(outer(of, doc)).map(|side| (side * part).round().max(1.0) as usize)
}

/// The picture as it lies and as sharp as it is to be.
fn made_over(base: &Base, doc: &Doc) -> Option<Base> {
    let sharp = doc.tune.of(Knob::Sharpness);
    (!doc.shape.is_plain() || sharp != 0).then(|| base.made_over(doc.shape, sharp, None))
}

/// What is saved: each pixel as it was, with all that was done.
pub fn finished(base: &Base, doc: &Doc, fonts: Option<&Letters>) -> Pixels {
    let [w, h] = result(base.size(), doc);
    let view = View { scale: f32::from(doc.size) / 100.0, at: outer(base.size(), doc)[0] };
    let over = made_over(base, doc);
    let scene = Scene { base: over.as_ref().unwrap_or(base), doc, fonts };
    let mut out = Pixels::clear(w, h);
    let more = padding(&scene, view.scale);
    if more == 0 {
        scene.lay_all(&mut Sheet { w, h, of: &mut out.of }, view, Care::Done);
    } else {
        let (w, h) = (w + 2 * more, h + 2 * more);
        let mut wider = Pixels::clear(w, h);
        let at = view.at.map(|at| at - more as f32 / view.scale);
        scene.lay_all(&mut Sheet { w, h, of: &mut wider.of }, View { at, ..view }, Care::Done);
        inner(&wider.of, w, more, &mut out);
    }
    scene.lay_stand(&mut Sheet { w, h, of: &mut out.of }, view);
    out
}

/// So many pixels more than are to be seen have to be there on each side, for what is made of those
/// beside others.
pub fn padding(scene: &Scene<'_>, scale: f32) -> usize {
    (scene.reach() * scale).ceil().min(240.0) as usize
}

/// Has `out` be what is inside of a sheet `w` wide that is `more` wider on each side.
pub fn inner(of: &[u32], w: usize, more: usize, out: &mut Pixels) {
    for (row, line) in out.of.chunks_exact_mut(out.w).enumerate() {
        line.copy_from_slice(&of[(row + more) * w + more..][..line.len()]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::tests::striped;
    use crate::pixels::word;
    use crate::shape::{Shape, Turn};
    use crate::stand::{Ground, Stand};
    use crate::tune::Tune;

    fn mark(what: What) -> Mark {
        Mark { what, color: [255, 0, 0], wide: 4.0, is_other: false }
    }

    fn marked(marks: Vec<Mark>) -> Doc {
        Doc::marked(marks)
    }

    #[test]
    fn without_anything_done_nothing_is_changed() {
        let base = striped(70, 50);
        assert_eq!(&finished(&base, &Doc::default(), None), base.whole().0);
        let cut = Doc { cut: Some([[10.4, 5.0], [30.0, 15.0]]), ..Doc::default() };
        let piece = finished(&base, &cut, None);
        assert_eq!((piece.w, piece.h), (20, 10));
        assert_eq!(piece.of[..20], base.whole().0.of[5 * 70 + 10..][..20]);
        // one that was drawn from its last corner and out of the picture
        let out = Doc { cut: Some([[99.0, 99.0], [60.0, 40.0]]), ..Doc::default() };
        let piece = finished(&base, &out, None);
        assert_eq!((piece.w, piece.h), (10, 10));
    }

    /// How much two pixels beside each other differ at most in a part of a row.
    fn steps(of: &[u32]) -> u32 {
        of.windows(2).map(|two| (two[0] & 0xff).abs_diff(two[1] & 0xff)).max().unwrap_or(0)
    }

    #[test]
    fn nothing_is_left_of_what_is_hidden_whatever_else_is_done() {
        let base = striped(200, 100);
        let blur = mark(What::Blur([[50.0, 20.0], [150.0, 80.0]]));
        let done = finished(&base, &marked(vec![blur.clone()]), None);
        let row = &done.of[50 * 200..][..200];
        assert_eq!(row[..50], base.whole().0.of[..50]);
        assert!(steps(&row[50..149]) < 24);
        assert_eq!(row[150..], base.whole().0.of[150..200]);
        // neither a lens nor sharp edges nor light bring it back
        let eye = mark(What::Zoom { from: [100.0, 50.0], to: [100.0, 50.0] });
        let tune = Tune::default().with(Knob::Sharpness, 100).with(Knob::Contrast, 100);
        let doc = Doc { tune, ..marked(vec![eye, blur.clone()]) };
        let done = finished(&base, &doc, None);
        assert!(steps(&done.of[50 * 200 + 60..][..80]) < 24);
        // nor does leaning, after which it lies elsewhere
        let mut doc = marked(vec![blur]);
        doc.lie(base.size(), Shape { lean: 60, ..Shape::default() });
        let [w, h] = result(base.size(), &doc);
        let done = finished(&base, &doc, None);
        assert!(steps(&done.of[h / 2 * w + w / 2 - 35..][..70]) < 24);
    }

    #[test]
    fn one_can_draw_on_what_was_blurred_later() {
        let base = striped(200, 100);
        let full = Mark { is_other: true, ..mark(What::Box([[60.0, 30.0], [90.0, 60.0]])) };
        let blur = mark(What::Blur([[50.0, 20.0], [150.0, 80.0]]));
        let done = finished(&base, &marked(vec![full, blur]), None);
        assert_eq!(done.of[45 * 200 + 75], word([255, 0, 0], 255));
    }

    #[test]
    fn what_is_shown_is_what_is_saved() {
        let base = striped(120, 90);
        let area = [[20.0, 20.0], [90.0, 60.0]];
        let all = [
            What::Arrow(area),
            What::Line(area),
            What::Oval(area),
            What::Spot(area),
            What::Number([30.0, 60.0], 2),
            What::Zoom { from: [30.0, 30.0], to: [80.0, 50.0] },
        ];
        let tune = Tune::default().with(Knob::Warmth, 40).with(Knob::Vignette, 50);
        let doc = Doc { tune, ..marked(all.map(mark).to_vec()) };
        let mut of = vec![0; 120 * 90];
        let mut sheet = Sheet { w: 120, h: 90, of: &mut of };
        let scene = Scene { base: &base, doc: &doc, fonts: None };
        scene.lay_all(&mut sheet, View::PLAIN, Care::Still);
        assert_eq!(of, finished(&base, &doc, None).of);
    }

    #[test]
    fn around_a_spot_it_is_darker() {
        let base = Base::new(Pixels { w: 90, h: 60, of: vec![word([200; 3], 255); 90 * 60] });
        let spots = [[[10.0, 10.0], [40.0, 50.0]], [[60.0, 10.0], [80.0, 50.0]]];
        let done = finished(&base, &marked(spots.map(What::Spot).map(mark).to_vec()), None);
        let light = |x: usize| done.of[30 * 90 + x] & 0xff;
        assert_eq!((light(25), light(70)), (200, 200));
        assert!(light(50) < 90 && light(2) < 90);
    }

    #[test]
    fn what_comes_of_it_is_as_large_as_was_said() {
        let base = striped(200, 100);
        let mut doc = Doc { size: 50, ..Doc::default() };
        doc.lie(base.size(), Shape::default().turned(Turn::Right));
        let done = finished(&base, &doc, None);
        assert_eq!((done.w, done.h), (50, 100));
        doc.size = 200;
        assert_eq!(finished(&base, &doc, None).h, 400);
        // on a ground there is room around it, and its corners are round
        let doc = Doc { stand: Some(Stand::on(Ground::Sea)), ..Doc::default() };
        let done = finished(&base, &doc, None);
        assert_eq!([done.w, done.h], result(base.size(), &doc));
        assert!(done.w > 220 && done.of.iter().all(|pixel| pixel >> 24 == 255));
        let bare = doc.bare();
        assert_eq!(result(base.size(), &bare), [200, 100]);
    }
}
