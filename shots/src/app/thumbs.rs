//! The small pictures in the list of the layers: what each of them is by itself, and what its mask
//! shows.

use qxtui::Size;
use qxtui::core::{Picture, Ui};
use qxtui::terminal::pictures::Still;

use super::small::still;
use super::{Msg, Shots};
use crate::base::{Base, Care};
use crate::draw::Sheet;
use crate::history::Doc;
use crate::layers::{Kind, Layer};
use crate::letters::Letters;
use crate::marks::Mark;
use crate::mix::Blend;
use crate::pixels::{Pixels, word};
use crate::scene::{Kept, Scene};
use crate::shape::Shape;
use crate::tune::Tune;
use crate::view::{View, sides};

/// What one is made of: the same is not made twice.
#[derive(Clone, Debug, PartialEq)]
pub struct Thumb {
    layer: Layer,
    shape: Shape,
    tune: Tune,
    /// What is hidden in all of them.
    hidden: Vec<Mark>,
    room: Size,
}

/// That of a layer, and that of its mask.
type Seen = (Thumb, Picture, Option<Picture>);

#[derive(Default)]
pub struct Thumbs {
    of: Vec<Seen>,
    asked: bool,
}

impl Thumbs {
    /// Those of a layer, of however long ago.
    pub fn get(&self, id: u32) -> Option<(&Picture, Option<&Picture>)> {
        let (_, own, mask) = self.of.iter().find(|(thumb, ..)| thumb.layer.id == id)?;
        Some((own, mask.as_ref()))
    }

    pub fn take(&mut self, ui: &mut Ui<Shots>, of: Vec<(Thumb, Still, Option<Still>)>) {
        self.asked = false;
        for (thumb, own, mask) in of {
            self.of.retain(|(was, ..)| was.layer.id != thumb.layer.id);
            let mask = mask.map(|mask| ui.picture(mask));
            self.of.push((thumb, ui.picture(own), mask));
        }
    }
}

/// Whether there is anything of it to be seen by itself.
pub fn is_shown(layer: &Layer) -> bool {
    !layer.is_change() && !layer.hides() && !layer.is_group()
}

impl Shots {
    fn thumb(&self, layer: &Layer, room: Size) -> Thumb {
        let now = &self.history.now;
        // how it lies over the others is no part of it
        let layer = Layer { name: None, is_seen: true, within: None, ..layer.clone() };
        let layer = Layer { much: 100, blend: Blend::Normal, ..layer };
        let tune = if layer.kind == Kind::Photo { now.tune } else { Tune::default() };
        Thumb { layer, shape: now.shape, tune, hidden: now.hidden().cloned().collect(), room }
    }

    /// Has those of some layers made that are others now, each of `room` pixels.
    pub fn want_thumbs(&mut self, ui: &mut Ui<Self>, which: &[usize], room: Size) {
        let Ok(base) = &self.base else { return };
        let layers = &self.history.now.layers;
        self.thumbs.of.retain(|(was, ..)| layers.iter().any(|layer| layer.id == was.layer.id));
        if self.thumbs.asked || self.history.before().is_some() || room.w < 8 || room.h < 8 {
            return;
        }
        let wanted: Vec<Thumb> = which
            .iter()
            .filter_map(|nth| layers.get(*nth))
            .map(|layer| self.thumb(layer, room))
            .filter(|thumb| !self.thumbs.of.iter().any(|(was, ..)| was == thumb))
            .collect();
        if wanted.is_empty() {
            return;
        }
        self.thumbs.asked = true;
        let (base, fonts) = (base.clone(), self.fonts.clone());
        ui.spawn(move |_| {
            let scale = room.w as f32 / sides(base.area())[0];
            let shape = wanted[0].shape;
            let over = (!shape.is_plain()).then(|| base.made_over(shape, 0, Some(scale * 2.0)));
            let base = over.as_ref().unwrap_or(&base);
            let made = wanted.into_iter().map(|thumb| {
                let (own, mask) = make(base, fonts.as_deref(), &thumb);
                (thumb, still(&own), mask.as_ref().map(still))
            });
            Msg::Thumbs(made.collect())
        });
    }
}

/// Of a picture that lies as it is to.
fn make(base: &Base, fonts: Option<&Letters>, of: &Thumb) -> (Pixels, Option<Pixels>) {
    let (w, h) = (of.room.w as usize, of.room.h as usize);
    let room = [w as f32, h as f32];
    let whole = View::fitting(base.area(), room);
    let mut doc = Doc { shape: of.shape, tune: of.tune, ..Doc::default() };
    doc.layers.clear();
    for mark in &of.hidden {
        doc.push(Kind::Mark(mark.clone()), None);
    }
    let nth = doc.push(Kind::Photo, None);
    doc.layers[nth] = match &of.layer.kind {
        // a piece of a picture is no more than that
        Kind::Placed(placed) if placed.piece.is_some() => of.layer.clone(),
        _ => Layer { mask: None, ..of.layer.clone() },
    };
    let mut own = Pixels::clear(w, h);
    if is_shown(&of.layer) {
        // what is small is seen from near
        let view = match of.layer.area() {
            Some([a, b]) => {
                let more = (b[0] - a[0]).max(b[1] - a[1]) * 0.08 + 4.0;
                View::fitting([a.map(|v| v - more), b.map(|v| v + more)], room)
            }
            None => whole,
        };
        let scene = Scene { base, doc: &doc, fonts };
        let sheet = &mut Sheet { w, h, of: &mut own.of };
        scene.lay_layer(nth, sheet, (view, Care::Quick), None, &mut Kept::default());
    }
    let mask = of.layer.mask.as_ref().map(|mask| {
        let cover = mask.cover([w, h], whole, &mut None);
        let mut out = Pixels::clear(w, h);
        let [a, b] = base.area().map(|at| whole.shown(at));
        for (nth, (pixel, much)) in out.of.iter_mut().zip(cover).enumerate() {
            let at = [nth % w, nth / w].map(|v| v as f32 + 0.5);
            if (0..2).all(|side| at[side] > a[side] && at[side] < b[side]) {
                // nothing is as dark as what it lies on, or it would not be seen where it ends
                let light = 24 + (u16::from(much) * 231 / 255) as u8;
                *pixel = word([light; 3], 255);
            }
        }
        out
    });
    (own, mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base::tests::striped;
    use crate::marks::What;
    use crate::mask::{Held, Mask, Piece};

    #[test]
    fn a_layer_is_seen_by_itself_and_its_mask_beside_it() {
        let base = striped(300, 200);
        let arrow = What::Arrow([[20.0, 20.0], [60.0, 40.0]]);
        let mark = Mark { what: arrow, color: [255, 0, 0], wide: 5.0, is_other: false };
        let mut layer = Layer::new(4, Kind::Mark(mark));
        let half = Mask::of(Piece::Box([[0.0; 2], [150.0, 200.0]], true));
        layer.mask = Some(Held::new(half));
        let thumb = |layer: Layer| Thumb {
            layer,
            shape: Shape::default(),
            tune: Tune::default(),
            hidden: Vec::new(),
            room: Size::new(48, 32),
        };
        let (own, mask) = make(&base, None, &thumb(layer));
        let red = own.of.iter().filter(|pixel| **pixel == word([255, 0, 0], 255)).count();
        assert!(red > 20 && own.of[0] == 0, "{red}");
        let mask = mask.unwrap();
        let row = &mask.of[16 * 48..][..48];
        assert!(row[10] == word([255; 3], 255) && row[40] == word([24; 3], 255));
        let (photo, mask) = make(&base, None, &thumb(Layer::new(0, Kind::Photo)));
        assert!(mask.is_none() && photo.of.iter().all(|pixel| pixel >> 24 == 255));
    }
}
