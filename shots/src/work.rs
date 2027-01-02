//! A picture with all that was done to it, as a file to go on with another day: what was opened, each
//! picture that lies on it, and every layer as it is and not as pixels. What is hidden is there in full
//! below what hides it, so that is no file to give away. In front stands what it looks like, for those
//! who only want to show it. Pure.

use std::sync::Arc;

use crate::base::Base;
use crate::curve::Curves;
use crate::filter::FILTERS;
use crate::history::Doc;
use crate::layers::{Fill, Kind, Layer, Placed};
use crate::letters::{Letters, STANDS, Script, Stands};
use crate::marks::{Mark, What};
use crate::mask::{Bits, Held, Lays, Map, Mask, Piece, Stroke};
use crate::mix::{BLENDS, Blend};
use crate::pixels::{Pixels, word};
use crate::scene;
use crate::shape::Shape;
use crate::stand::{GROUNDS, Ground, Stand};
use crate::tune::{Knob, Tune};

const MARK: &[u8] = b"shots\0\r\n";
/// What a later one writes that an earlier one can't read is another number.
const VERSION: u32 = 1;
/// No side of the picture in front is longer.
const SHOWN: usize = 1600;
/// The ending of such a file.
pub const ENDING: &str = "shots";
/// How wide a line can be.
const WIDE: std::ops::Range<f32> = 0.01..1e5;
/// Masks in masks go no deeper.
const DEEP: usize = 200;

/// A picture that is worked on.
#[derive(Clone, Debug)]
pub struct Work {
    pub base: Arc<Base>,
    pub doc: Doc,
    /// What the picture was called that was opened first. Only where this is from a file of its own.
    pub name: Option<String>,
}

impl From<Base> for Work {
    fn from(base: Base) -> Self {
        Self { base: Arc::new(base), doc: Doc::default(), name: None }
    }
}

pub fn is_one(bytes: &[u8]) -> bool {
    bytes.starts_with(MARK)
}

impl Work {
    /// The file of it. Takes its time. `None` where a picture of it can't be packed.
    ///
    /// After the mark and the version, which are 12 bytes, it says how large what comes of it is, then
    /// how long the picture of that is, and then that picture as a PNG. files reads it there, whatever
    /// the version is: it stays where it is.
    pub fn packed(&self, fonts: Option<&Letters>) -> Option<Vec<u8>> {
        let mut doc = Out { bases: vec![Arc::clone(&self.base)], ..Out::default() };
        self.doc.put(&mut doc);
        let mut out = Out { of: MARK.to_vec(), ..Out::default() };
        VERSION.put(&mut out);
        for side in scene::result(self.base.size(), &self.doc) {
            (side as u32).put(&mut out);
        }
        out.bytes(&scene::shown(&self.base, &self.doc, fonts, SHOWN).png()?);
        self.name.clone().unwrap_or_default().put(&mut out);
        (doc.bases.len() as u32).put(&mut out);
        for base in &doc.bases {
            base.is_photo.put(&mut out);
            out.bytes(&base.file()?);
        }
        out.bytes(&doc.of);
        Some(out.of)
    }

    /// Reads one. Its pictures are files again, which `open` opens.
    pub fn read(
        bytes: &[u8],
        open: impl Fn(Vec<u8>) -> Result<Base, String>,
    ) -> Result<Self, String> {
        let broken = || "This file is damaged".to_owned();
        let mut from = In::new(bytes.strip_prefix(MARK).ok_or("This is no file of shots")?);
        if u32::get(&mut from).ok_or_else(broken)? > VERSION {
            return Err("This was made by a newer shots than this one".into());
        }
        // what it looks like is made anew of what it is
        from.take(8).and_then(|_| from.bytes()).ok_or_else(broken)?;
        let name = String::get(&mut from).ok_or_else(broken)?;
        let mut bases = Vec::new();
        for _ in 0..u32::get(&mut from).ok_or_else(broken)? {
            let is_photo = bool::get(&mut from).ok_or_else(broken)?;
            let mut base = open(from.bytes().ok_or_else(broken)?.to_vec())?;
            base.is_photo = is_photo;
            bases.push(Arc::new(base));
        }
        let of = from.bytes().ok_or_else(broken)?;
        let base = bases.first().cloned().ok_or_else(broken)?;
        let mut from = In { bases, ..In::new(of) };
        let doc = Doc::get(&mut from).and_then(sound).filter(|_| from.of.is_empty());
        Ok(Self { base, doc: doc.ok_or_else(broken)?, name: Some(name) })
    }
}

/// What is written, and what was already, of which only is said that it is that again.
#[derive(Default)]
struct Out {
    of: Vec<u8>,
    bases: Vec<Arc<Base>>,
    masks: Vec<Held<Mask>>,
    bits: Vec<Held<Bits>>,
}

struct In<'a> {
    of: &'a [u8],
    bases: Vec<Arc<Base>>,
    masks: Vec<Held<Mask>>,
    bits: Vec<Held<Bits>>,
    deep: usize,
}

impl Out {
    fn bytes(&mut self, of: &[u8]) {
        (of.len() as u32).put(self);
        self.of.extend_from_slice(of);
    }
}

impl<'a> In<'a> {
    fn new(of: &'a [u8]) -> Self {
        Self { of, bases: Vec::new(), masks: Vec::new(), bits: Vec::new(), deep: 0 }
    }

    fn take(&mut self, many: usize) -> Option<&'a [u8]> {
        let (of, rest) = self.of.split_at_checked(many)?;
        self.of = rest;
        Some(of)
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let many = u32::get(self)?;
        self.take(many as usize)
    }
}

/// Something that is written so that the same comes back.
trait Kept: Sized {
    fn put(&self, to: &mut Out);
    /// `None` of what was not written so.
    fn get(from: &mut In<'_>) -> Option<Self>;
}

macro_rules! numbers {
    ($($of:ty),*) => {$(
        impl Kept for $of {
            fn put(&self, to: &mut Out) {
                to.of.extend(self.to_le_bytes());
            }

            fn get(from: &mut In<'_>) -> Option<Self> {
                from.take(size_of::<Self>())?.try_into().ok().map(Self::from_le_bytes)
            }
        }
    )*};
}

numbers!(u8, i16, u32);

/// One after the other, as they are named.
macro_rules! kept {
    ($($of:ident { $($part:ident),* })*) => {$(
        impl Kept for $of {
            fn put(&self, to: &mut Out) {
                $(self.$part.put(to);)*
            }

            fn get(from: &mut In<'_>) -> Option<Self> {
                Some(Self { $($part: Kept::get(from)?),* })
            }
        }
    )*};
}

kept! {
    Shape { is_mirrored, quarters, lean, tilts }
    Stand { ground, margin, round, shadow }
    Mark { what, color, wide, is_other }
    Stroke { way, wide, soft, much, lays, within }
    Placed { base, name, middle, scale, turn, is_mirrored, tune, piece, pulled }
    Mask { shows, of, is_on }
    Layer { id, name, kind, is_seen, much, blend, mask, within }
    Curves { of }
    Script { font, is_bold, leans, stands }
    Doc { shape, cut, layers, tune, stand, size, pick, next }
}

/// As the place it has among all there are.
macro_rules! named {
    ($($of:ty: $all:expr;)*) => {$(
        impl Kept for $of {
            fn put(&self, to: &mut Out) {
                let nth = $all.position(|of| of == *self).unwrap_or_default();
                (nth as u8).put(to);
            }

            fn get(from: &mut In<'_>) -> Option<Self> {
                let nth = u8::get(from)?;
                $all.nth(nth.into())
            }
        }
    )*};
}

named! {
    Blend: BLENDS.iter().map(|(of, _)| *of);
    crate::filter::Filter: FILTERS.iter().map(|(of, ..)| *of);
    Ground: GROUNDS.iter().filter_map(|(_, of)| *of);
    Stands: STANDS.iter().map(|(of, _)| *of);
}

impl Kept for f32 {
    fn put(&self, to: &mut Out) {
        to.of.extend(self.to_le_bytes());
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        let of = Self::from_le_bytes(from.take(4)?.try_into().ok()?);
        // no picture has places as far away
        (of.is_finite() && of.abs() < 1e6).then_some(of)
    }
}

impl Kept for bool {
    fn put(&self, to: &mut Out) {
        u8::from(*self).put(to);
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        Some(u8::get(from)? != 0)
    }
}

impl Kept for String {
    fn put(&self, to: &mut Out) {
        to.bytes(self.as_bytes());
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        Self::from_utf8(from.bytes()?.to_vec()).ok()
    }
}

impl<T: Kept, const N: usize> Kept for [T; N] {
    fn put(&self, to: &mut Out) {
        self.iter().for_each(|of| of.put(to));
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        let all: Option<Vec<T>> = (0..N).map(|_| T::get(from)).collect();
        all?.try_into().ok()
    }
}

impl<T: Kept> Kept for Vec<T> {
    fn put(&self, to: &mut Out) {
        (self.len() as u32).put(to);
        self.iter().for_each(|of| of.put(to));
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        // one that says it has more than there is ends where that does
        (0..u32::get(from)?).map(|_| T::get(from)).collect()
    }
}

impl<T: Kept> Kept for Option<T> {
    fn put(&self, to: &mut Out) {
        self.is_some().put(to);
        if let Some(of) = self {
            of.put(to);
        }
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        Some(if bool::get(from)? { Some(T::get(from)?) } else { None })
    }
}

impl Kept for Arc<Base> {
    fn put(&self, to: &mut Out) {
        let nth = to.bases.iter().position(|of| Arc::ptr_eq(of, self)).unwrap_or_else(|| {
            to.bases.push(Arc::clone(self));
            to.bases.len() - 1
        });
        (nth as u32).put(to);
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        let nth = u32::get(from)?;
        from.bases.get(nth as usize).cloned()
    }
}

/// What many hold is written once: nothing, and it follows, or which one it was.
macro_rules! shared {
    ($($of:ident in $all:ident;)*) => {$(
        impl Kept for Held<$of> {
            fn put(&self, to: &mut Out) {
                let nth = to.$all.iter().position(|of| of == self).map_or(0, |nth| nth + 1);
                (nth as u32).put(to);
                if nth == 0 {
                    (**self).put(to);
                    to.$all.push(self.clone());
                }
            }

            fn get(from: &mut In<'_>) -> Option<Self> {
                if let Some(nth) = (u32::get(from)? as usize).checked_sub(1) {
                    return from.$all.get(nth).cloned();
                }
                from.deep += 1;
                let of = (from.deep < DEEP).then(|| $of::get(from))?.map(Held::new)?;
                from.deep -= 1;
                from.$all.push(of.clone());
                Some(of)
            }
        }
    )*};
}

shared! {
    Mask in masks;
    Bits in bits;
}

impl Kept for Held<Stroke> {
    fn put(&self, to: &mut Out) {
        (**self).put(to);
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        Stroke::get(from).map(Held::new)
    }
}

impl Kept for Held<Vec<[f32; 2]>> {
    fn put(&self, to: &mut Out) {
        (**self).put(to);
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        Vec::get(from).map(Held::new)
    }
}

/// As a grey picture: there is much of it, and little in it.
impl Kept for Bits {
    fn put(&self, to: &mut Out) {
        let of = self.of.iter().map(|part| word([*part; 3], 255)).collect();
        to.bytes(&Pixels { w: self.w, h: self.h, of }.png().unwrap_or_default());
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        let Pixels { w, h, of } = Pixels::of_png(from.bytes()?.to_vec())?;
        Some(Self { w, h, of: of.iter().map(|pixel| *pixel as u8).collect() })
    }
}

impl Kept for Map {
    fn put(&self, to: &mut Out) {
        self.parts().put(to);
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        Kept::get(from).map(Self::of_parts)
    }
}

impl Kept for Tune {
    fn put(&self, to: &mut Out) {
        Knob::ALL.iter().for_each(|(knob, _)| self.of(*knob).put(to));
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        let add = |tune: Self, (knob, _): &(Knob, &str)| Some(tune.with(*knob, i16::get(from)?));
        Knob::ALL.iter().try_fold(Self::default(), add)
    }
}

/// Each kind by its number, and what it has after that.
macro_rules! kinds {
    ($($of:ident { $($nth:literal: $kind:ident $(($($part:ident),*))?,)* })*) => {$(
        impl Kept for $of {
            fn put(&self, to: &mut Out) {
                match self {
                    $(Self::$kind $(($($part),*))? => {
                        $nth.put(to);
                        $($($part.put(to);)*)?
                    })*
                }
            }

            fn get(from: &mut In<'_>) -> Option<Self> {
                Some(match u8::get(from)? {
                    $($nth => {
                        $($(let $part = Kept::get(from)?;)*)?
                        Self::$kind $(($($part),*))?
                    })*
                    _ => return None,
                })
            }
        }
    )*};
}

kinds! {
    Fill {
        0u8: Plain(color),
        1u8: Fade(ends, colors, is_clear),
    }
    Lays {
        0u8: Color(color),
        1u8: Nothing,
        2u8: Taken(by),
        3u8: Healed(by),
        4u8: Lit(much),
    }
    Piece {
        0u8: Stroke(stroke),
        1u8: Box(area, shows),
        2u8: Oval(area, shows),
        3u8: Way(way, shows),
        4u8: Fade(ends),
        5u8: Alike(bits, map, shows),
        6u8: In(mask, shows),
        7u8: Turn,
        8u8: Soften(far),
    }
    Kind {
        0u8: Photo,
        1u8: Placed(placed),
        2u8: Mark(mark),
        3u8: Paint(strokes),
        4u8: Fill(fill),
        5u8: Light(tune),
        6u8: Filter(filter, set),
        7u8: Curves(curves),
        8u8: Group(is_apart),
    }
}

impl Kept for What {
    fn put(&self, to: &mut Out) {
        let (nth, area) = match self {
            What::Arrow(area) => (0u8, area),
            What::Line(area) => (1, area),
            What::Box(area) => (2, area),
            What::Oval(area) => (3, area),
            What::Blur(area) => (4, area),
            What::Spot(area) => (5, area),
            What::Zoom { from, to: at } => (6, &[*from, *at]),
            What::Pen { way, is_marker } => {
                7u8.put(to);
                is_marker.put(to);
                return way.put(to);
            }
            What::Text { at, says, room, script } => {
                8u8.put(to);
                at.put(to);
                says.put(to);
                room.put(to);
                return script.put(to);
            }
            What::Number(at, nth) => {
                9u8.put(to);
                at.put(to);
                return nth.put(to);
            }
        };
        nth.put(to);
        area.put(to);
    }

    fn get(from: &mut In<'_>) -> Option<Self> {
        Some(match u8::get(from)? {
            0 => What::Arrow(Kept::get(from)?),
            1 => What::Line(Kept::get(from)?),
            2 => What::Box(Kept::get(from)?),
            3 => What::Oval(Kept::get(from)?),
            4 => What::Blur(Kept::get(from)?),
            5 => What::Spot(Kept::get(from)?),
            6 => What::Zoom { from: Kept::get(from)?, to: Kept::get(from)? },
            7 => What::Pen { is_marker: Kept::get(from)?, way: Kept::get(from)? },
            8 => What::Text {
                at: Kept::get(from)?,
                says: Kept::get(from)?,
                room: Kept::get(from)?,
                script: Kept::get(from)?,
            },
            9 => What::Number(Kept::get(from)?, Kept::get(from)?),
            _ => return None,
        })
    }
}

/// What was read, if it can have been made here; where something is only more than there can be, it is
/// as much as that.
fn sound(mut doc: Doc) -> Option<Doc> {
    let ids: Vec<u32> = doc.layers.iter().map(|layer| layer.id).collect();
    let is_twice = |nth: usize| ids[..nth].contains(&ids[nth]);
    let photos = doc.layers.iter().filter(|layer| layer.kind == Kind::Photo).count();
    let is_lost =
        ids.is_empty() || ids.len() > 10_000 || photos > 1 || (0..ids.len()).any(is_twice);
    if is_lost || doc.shape.quarters > 3 || !doc.has_sound_groups() {
        return None;
    }
    doc.next = doc.next.max(ids.iter().max()?.checked_add(1)?);
    doc.shape.lean = doc.shape.lean.clamp(-Shape::MOST, Shape::MOST);
    doc.shape.tilts = doc.shape.tilts.map(|by| by.clamp(-Shape::FAR, Shape::FAR));
    doc.size = doc.size.clamp(10, 200);
    if let Some(stand) = &mut doc.stand {
        for part in [&mut stand.margin, &mut stand.round, &mut stand.shadow] {
            *part = (*part).clamp(0, 100);
        }
    }
    let is_stroke = |stroke: &Stroke| !stroke.way.is_empty() && WIDE.contains(&stroke.wide);
    let is_sound = |mask: &Mask| {
        let is_piece = |piece: &Piece| match piece {
            Piece::Stroke(stroke) => is_stroke(stroke),
            Piece::Way(way, _) => !way.is_empty(),
            Piece::Soften(far) => *far >= 0.0,
            _ => true,
        };
        mask.of.iter().all(is_piece)
    };
    for layer in &mut doc.layers {
        layer.much = layer.much.clamp(0, 100);
        let is_kind = match &mut layer.kind {
            Kind::Placed(placed) => {
                let is_one = |to: [[f32; 2]; 4]| Map::onto(placed.base.area(), to).is_some();
                (1e-4..1e4).contains(&placed.scale) && placed.pulled.is_none_or(is_one)
            }
            Kind::Mark(mark) => {
                let has_way = !matches!(&mark.what, What::Pen { way, .. } if way.is_empty());
                has_way && WIDE.contains(&mark.wide)
            }
            Kind::Curves(curves) => curves.is_sound(),
            Kind::Paint(strokes) => strokes.iter().all(|stroke| is_stroke(stroke)),
            Kind::Filter(filter, set) => {
                for (to, (_, [least, most, _])) in set.iter_mut().zip(filter.slides()) {
                    *to = (*to).clamp(*least, *most);
                }
                true
            }
            _ => true,
        };
        if !is_kind || layer.mask.as_ref().is_some_and(|mask| !is_sound(mask)) {
            return None;
        }
        if layer.hides() {
            // nothing of it lets anything through, whatever a file says
            (layer.much, layer.blend, layer.mask) = (100, Blend::Normal, None);
        }
    }
    Some(doc)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::Filter;
    use crate::mask::Bits;

    fn open(bytes: Vec<u8>) -> Result<Base, String> {
        let picture = Pixels::of_png(bytes.clone()).ok_or("no picture")?;
        Ok(Base::read(picture, bytes, false))
    }

    fn base(w: usize, color: [u8; 3]) -> Arc<Base> {
        Arc::new(Base::new(Pixels { w, h: 40, of: vec![word(color, 255); w * 40] }))
    }

    /// With something of each kind in it.
    fn work() -> Work {
        let (photo, other) = (base(60, [90; 3]), base(20, [0, 200, 60]));
        let area = [[4.0, 5.0], [30.0, 20.0]];
        let bits = Held::new(Bits { w: 6, h: 4, of: (0..24).map(|nth| nth * 11).collect() });
        let pieces = vec![
            Piece::Box(area, true),
            Piece::Oval(area, false),
            Piece::Way(Held::new(vec![[1.0, 2.0], [9.0, 2.0], [5.0, 9.0]]), true),
            Piece::Alike(bits.clone(), Map::shift([2.0, 1.0]), true),
            Piece::Turn,
            Piece::Soften(1.5),
        ];
        let mask = Held::new(Mask { of: pieces, ..Mask::plain(false) });
        let stroke = |lays: Lays| {
            let (way, within) = (vec![[3.0, 4.0], [20.0, 9.0]], Some(mask.clone()));
            let (wide, soft, much) = (6.0, 0.4, 0.8);
            Held::new(Stroke { way, wide, soft, much, lays, within })
        };
        let all = [
            Lays::Color([1, 2, 3]),
            Lays::Nothing,
            Lays::Taken([8.0, -2.0]),
            Lays::Healed(None),
            Lays::Healed(Some([-30.0, 4.0])),
            Lays::Lit(-1.0),
        ];
        let mark = |what| Kind::Mark(Mark { what, color: [255, 0, 9], wide: 3.5, is_other: true });
        let script = Script {
            font: Some("Noto Serif".into()),
            is_bold: false,
            leans: true,
            stands: Stands::Right,
        };
        let mut curves = Curves::default();
        curves.add(2, [0.3, 0.6]);
        let kinds = [
            mark(What::Arrow(area)),
            mark(What::Line(area)),
            mark(What::Box(area)),
            mark(What::Oval(area)),
            mark(What::Pen { way: vec![[1.0; 2], [7.0; 2]], is_marker: true }),
            mark(What::Text { at: [3.0; 2], says: "Blå\nhav".into(), room: [20.0, 9.0], script }),
            mark(What::Number([9.0; 2], 12)),
            mark(What::Spot(area)),
            mark(What::Zoom { from: [4.0; 2], to: [40.0, 30.0] }),
            Kind::Placed(Placed {
                turn: 0.4,
                piece: Some(area),
                ..Placed::new(other, "leaf".into(), [30.0, 20.0])
            }),
            Kind::Placed(Placed {
                pulled: Some([[3.0, 1.0], [55.0, -4.0], [60.0, 40.0], [0.0, 44.0]]),
                ..Placed::new(Arc::clone(&photo), "itself".into(), [30.0, 20.0])
            }),
            Kind::Paint(all.map(stroke).to_vec()),
            Kind::Fill(Fill::Plain([9, 8, 7])),
            Kind::Fill(Fill::Fade(area, [[9, 8, 7], [0; 3]], true)),
            Kind::Light(Tune::default().with(Knob::Warmth, 30)),
            Kind::Filter(Filter::Motion, [20, -30]),
            Kind::Curves(curves),
        ];
        let mut doc = Doc { size: 50, ..Doc::default() };
        doc.cut = Some([[2.0, 2.0], [50.0, 30.0]]);
        doc.shape = Shape { is_mirrored: true, quarters: 2, lean: -35, tilts: [4, -9] };
        doc.stand = Some(Stand::on(Ground::Sea));
        doc.tune = Tune::default().with(Knob::Exposure, -20);
        for kind in kinds {
            doc.push(kind, None);
        }
        doc.push(mark(What::Blur(area)), None);
        let nth = doc.layers.len() - 2;
        let layer = &mut doc.layers[nth];
        (layer.blend, layer.much, layer.is_seen) = (Blend::Overlay, 40, false);
        (layer.name, layer.mask) = (Some("Mine".into()), Some(mask.clone()));
        doc.pick = Some(Held::new(Mask::of(Piece::In(mask, true))));
        doc.group(&[4, 5, 6]);
        let nth = doc.group(&[9, 12]).unwrap();
        (doc.layers[nth].kind, doc.layers[nth].much) = (Kind::Group(true), 70);
        Work { base: photo, doc, name: Some("hills.jpg".into()) }
    }

    /// What is held is another thing once it was read: what it says is the same.
    fn told(doc: &Doc) -> String {
        let mut out = Out::default();
        doc.put(&mut out);
        format!("{:?}", (out.of.len(), &out.of, out.masks.len(), out.bits.len()))
    }

    #[test]
    fn all_of_it_comes_back() {
        let work = work();
        let bytes = work.packed(None).unwrap();
        assert!(is_one(&bytes) && !is_one(b"\x89PNG"));
        let back = Work::read(&bytes, open).unwrap();
        assert_eq!((told(&back.doc), &back.name), (told(&work.doc), &work.name));
        assert_eq!(back.base.whole().0, work.base.whole().0);
        // what is the same picture, and the same mask, is so again
        let is_photo = |layer: &Layer| matches!(&layer.kind, Kind::Placed(placed) if Arc::ptr_eq(&placed.base, &back.base));
        assert_eq!(back.doc.layers.iter().filter(|layer| is_photo(layer)).count(), 1);
        assert_eq!(back.packed(None).unwrap(), bytes);
        let later = [&bytes[..8], &[9], &bytes[9..]].concat();
        assert!(Work::read(&later, open).unwrap_err().contains("newer"));
    }

    #[test]
    fn what_it_looks_like_stands_in_front_as_it_would_be_saved() {
        let (secret, plain) = ([0xff12_3456, 0xfff0_2080], 0xffe8_d8b0);
        // a part of it is to be seen by nobody
        let of = |at: usize| match at % 2400 {
            x if x < 900 => secret[x / 14 % 2],
            _ => plain,
        };
        let of = (0..2400 * 900).map(of).collect();
        let base = Arc::new(Base::new(Pixels { w: 2400, h: 900, of }));
        let mut doc = Doc::default();
        let what = What::Blur([[0.0; 2], [900.0, 900.0]]);
        doc.push(Kind::Mark(Mark { what, color: [0; 3], wide: 4.0, is_other: false }), None);
        for (size, real, small) in [(100, [2400, 900], [1584, 594]), (50, [1200, 450], [1200, 450])]
        {
            doc.size = size;
            let work = Work { base: Arc::clone(&base), doc: doc.clone(), name: None };
            let bytes = work.packed(None).unwrap();
            let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
            assert_eq!([number(12), number(16)], real);
            let front = &bytes[24..24 + number(20) as usize];
            assert!(front.starts_with(b"\x89PNG") && front.ends_with(b"IEND\xaeB\x60\x82"));
            let front = crate::open::of_bytes(front.to_vec()).unwrap();
            let front = front.whole().0;
            assert_eq!([front.w, front.h], small);
            assert!(
                !front.of.iter().any(|pixel| secret.contains(pixel)),
                "what is hidden is there"
            );
            assert_eq!(front.of[front.w - 1], plain);
        }
    }

    #[test]
    fn one_that_is_broken_is_said_to_be_and_breaks_nothing() {
        let bytes = work().packed(None).unwrap();
        for end in 0..bytes.len() {
            assert!(Work::read(&bytes[..end], open).is_err(), "{end}");
        }
        // whatever comes of it can be looked at
        let front = 24 + u32::from_le_bytes(bytes[20..24].try_into().unwrap()) as usize;
        for nth in (12..24).chain(front..bytes.len()) {
            for to in [0, 1, 7, 128, 255] {
                let mut of = bytes.clone();
                of[nth] = to;
                let Ok(back) = Work::read(&of, open) else { continue };
                assert!(back.doc.layers.iter().all(|layer| !layer.hides() || layer.is_plain()));
                if nth % 9 == 0 && to == 7 {
                    let scene =
                        crate::scene::Scene { base: &back.base, doc: &back.doc, fonts: None };
                    let mut all = vec![0; 30 * 20];
                    let sheet = &mut crate::draw::Sheet { w: 30, h: 20, of: &mut all };
                    let view = crate::view::View { scale: 0.5, at: [0.0; 2] };
                    scene.lay_all(sheet, view, crate::base::Care::Quick);
                }
            }
        }
    }
}
