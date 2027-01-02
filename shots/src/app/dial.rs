//! What can be slid from a least to a most: the light of the picture, how it leans, the room around it.
//! The small pictures to choose from are of the same kind: one goes from each to the next. Pure.

use crate::filter::{FILTERS, Filter};
use crate::history::Doc;
use crate::layers::Kind;
use crate::mask::Map;
use crate::save::Export;
use crate::shape::Shape;
use crate::stand::{GROUNDS, Stand};
use crate::tune::{Knob, LOOKS, Tune};
use crate::view::At;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dial {
    Tune(Knob),
    Lean,
    /// From which side it is seen: how much larger it is at its right, or at its top.
    Tilt(usize),
    Size,
    Look,
    Ground,
    Margin,
    Round,
    Shadow,
    /// How much of a layer covers.
    Much,
    /// How large one that lies on the picture is, and how far it is turned.
    Large,
    Turned,
    /// Which filter a layer is, and how that is set.
    Filter,
    Set(Filter, usize),
    Brush(Bristle),
    /// What the wand takes for alike, and how soft the edge is of what is chosen.
    Alike,
    Edge,
    /// The colour one draws with.
    Ink(usize),
    /// How good the file is that is saved.
    Quality,
}

/// What a brush is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Bristle {
    Size,
    Soft,
    Much,
}

/// What is not one of those that are offered.
pub const NONE: i16 = -1;

/// Which one of [`LOOKS`] is made for the picture.
const AUTO: usize = 1;

/// What a look does, where `auto` is what this picture wants.
pub fn look(nth: usize, auto: Tune) -> Tune {
    if nth == AUTO { auto } else { LOOKS[nth.min(LOOKS.len() - 1)].1 }
}

impl Dial {
    pub fn name(self) -> &'static str {
        match self {
            Dial::Tune(knob) => Knob::ALL[knob as usize].1,
            Dial::Lean => "lean",
            Dial::Tilt(nth) => ["sideways", "upright"][nth],
            Dial::Size => "size",
            Dial::Look => "look",
            Dial::Ground => "ground",
            Dial::Margin => "margin",
            Dial::Round => "corners",
            Dial::Shadow => "shadow",
            Dial::Much | Dial::Brush(Bristle::Much) => "opacity",
            Dial::Large | Dial::Brush(Bristle::Size) => "size",
            Dial::Turned => "turn",
            Dial::Filter => "filter",
            Dial::Set(filter, nth) => filter.slides()[nth].0,
            Dial::Brush(Bristle::Soft) => "softness",
            Dial::Alike => "reach",
            Dial::Edge => "soft edge",
            Dial::Ink(nth) => ["hue", "fullness", "lightness"][nth],
            Dial::Quality => "quality",
        }
    }

    /// One of some small pictures is chosen with it.
    pub fn is_choice(self) -> bool {
        matches!(self, Dial::Look | Dial::Ground | Dial::Filter)
    }

    /// Its least, its most, and where it rests.
    pub fn range(self) -> [i16; 3] {
        match self {
            Dial::Tune(knob) => [knob.least(), 100, 0],
            Dial::Lean => [-Shape::MOST, Shape::MOST, 0],
            Dial::Tilt(_) => [-Shape::FAR, Shape::FAR, 0],
            Dial::Size => [10, 200, 100],
            Dial::Much => [0, 100, 100],
            Dial::Large => [2, 400, 100],
            Dial::Turned => [-180, 180, 0],
            Dial::Filter => [0, FILTERS.len() as i16 - 1, 0],
            Dial::Set(filter, nth) => filter.slides()[nth].1,
            Dial::Brush(Bristle::Size) => [1, 400, 36],
            Dial::Brush(Bristle::Soft) => [0, 100, 40],
            Dial::Brush(Bristle::Much) => [1, 100, 100],
            Dial::Alike => [1, 100, 30],
            Dial::Edge => [0, 100, 0],
            Dial::Ink(0) => [0, 359, 0],
            Dial::Ink(nth) => [0, 100, [0, 100, 50][nth]],
            Dial::Quality => [10, 100, Export::default().quality],
            Dial::Look => [0, LOOKS.len() as i16 - 1, 0],
            Dial::Ground => [0, GROUNDS.len() as i16 - 1, 0],
            Dial::Margin => [0, 100, Stand::on(crate::stand::Ground::Own).margin],
            Dial::Round => [0, 100, Stand::on(crate::stand::Ground::Own).round],
            Dial::Shadow => [0, 100, Stand::on(crate::stand::Ground::Own).shadow],
        }
    }

    /// Where one that is at `to` is seen along its way, 0 to 1. What leans does so by little, so that
    /// most of the way is for that.
    pub fn place(self, to: i16) -> f32 {
        let [least, most, rest] = self.range().map(f32::from);
        let to = f32::from(to).clamp(least, most);
        match self {
            Dial::Lean => 0.5 + 0.5 * (to.abs() / most).powf(0.5).copysign(to),
            Dial::Size | Dial::Large if to > rest => 0.5 + 0.5 * (to - rest) / (most - rest),
            Dial::Size | Dial::Large => 0.5 * (to - least) / (rest - least),
            // one that is small is set by the pixel, and a large one is not
            Dial::Brush(Bristle::Size) => ((to - least) / (most - least)).sqrt(),
            _ => (to - least) / (most - least),
        }
    }

    /// What is at a place along the way. Near to where it rests it is that.
    pub fn at(self, place: f32) -> i16 {
        let [least, most, rest] = self.range();
        let place = place.clamp(0.0, 1.0);
        // where it rests is a place like any other for these
        let is_free = matches!(self, Dial::Brush(_) | Dial::Ink(_) | Dial::Alike);
        if !is_free && (place - self.place(rest)).abs() < 0.02 {
            return rest;
        }
        let [low, high, mid] = [least, most, rest].map(f32::from);
        let off = place * 2.0 - 1.0;
        let to = match self {
            Dial::Lean => (off * off * high).copysign(off),
            Dial::Size | Dial::Large if off > 0.0 => mid + off * (high - mid),
            Dial::Size | Dial::Large => low + (off + 1.0) * (mid - low),
            Dial::Brush(Bristle::Size) => low + place * place * (high - low),
            _ => low + place * (high - low),
        };
        (to.round() as i16).clamp(least, most)
    }

    /// It is not the picture's, but that of what one holds.
    pub fn is_hand(self) -> bool {
        matches!(self, Dial::Brush(_) | Dial::Alike | Dial::Edge | Dial::Ink(_) | Dial::Quality)
    }

    /// How far it is slid, for the layer that is chosen where it is one of a layer's.
    pub fn of(self, doc: &Doc, chosen: Option<usize>, auto: Tune) -> i16 {
        let stand = doc.stand.unwrap_or(Stand::on(crate::stand::Ground::Own));
        let layer = chosen.or(doc.photo()).and_then(|nth| doc.layers.get(nth));
        let placed = || match &layer?.kind {
            Kind::Placed(placed) => Some(placed),
            _ => None,
        };
        match self {
            Dial::Tune(knob) => doc.tune_of(chosen).of(knob),
            Dial::Lean => doc.shape.lean,
            Dial::Tilt(nth) => doc.shape.tilts[nth],
            Dial::Size => doc.size,
            Dial::Look => (0..LOOKS.len())
                .find(|nth| look(*nth, auto) == doc.tune_of(chosen))
                .map_or(NONE, |nth| nth as i16),
            Dial::Ground => {
                let on = doc.stand.map(|stand| stand.ground);
                GROUNDS.iter().position(|(_, of)| *of == on).map_or(NONE, |nth| nth as i16)
            }
            Dial::Margin => stand.margin,
            Dial::Round => stand.round,
            Dial::Shadow => stand.shadow,
            Dial::Much => layer.map_or(100, |layer| layer.much),
            Dial::Large => {
                placed().map_or(100, |placed| (placed.scale * 100.0).round().min(999.0) as i16)
            }
            Dial::Turned => placed().map_or(0, |placed| placed.turn.to_degrees().round() as i16),
            Dial::Filter => match layer.map(|layer| &layer.kind) {
                Some(Kind::Filter(filter, _)) => *filter as i16,
                _ => NONE,
            },
            Dial::Set(_, nth) => match layer.map(|layer| &layer.kind) {
                Some(Kind::Filter(_, set)) => set[nth],
                _ => 0,
            },
            Dial::Brush(_) | Dial::Alike | Dial::Edge | Dial::Ink(_) | Dial::Quality => 0,
        }
    }

    /// Slides it in `doc`, which is of a picture `of` that size and was as `before` when this began.
    pub fn slide(
        self,
        before: &Doc,
        doc: &mut Doc,
        (of, auto): (At, Tune),
        chosen: Option<usize>,
        to: i16,
    ) {
        let [least, most, _] = self.range();
        let to = to.clamp(least, most);
        match self {
            Dial::Tune(knob) => {
                let tune = doc.tune_mut(chosen);
                *tune = tune.with(knob, to);
            }
            Dial::Lean | Dial::Tilt(_) => {
                // from how it was, and not from one little step to the next: what hides something
                // would get larger with each
                doc.clone_from(before);
                let mut shape = before.shape;
                match self {
                    Dial::Tilt(nth) => shape.tilts[nth] = to,
                    _ => shape.lean = to,
                }
                doc.lie(of, shape);
            }
            Dial::Size => doc.size = to,
            Dial::Look => *doc.tune_mut(chosen) = look(to as usize, auto),
            Dial::Ground => {
                let on = GROUNDS[to as usize].1;
                doc.stand = on.map(|ground| match doc.stand.or(before.stand) {
                    Some(stand) => Stand { ground, ..stand },
                    None => Stand::on(ground),
                });
            }
            Dial::Margin | Dial::Round | Dial::Shadow => {
                let Some(stand) = &mut doc.stand else { return };
                match self {
                    Dial::Margin => stand.margin = to,
                    Dial::Round => stand.round = to,
                    _ => stand.shadow = to,
                }
            }
            Dial::Much | Dial::Large | Dial::Turned | Dial::Filter | Dial::Set(..) => {
                let nth = chosen.or(doc.photo());
                let Some(layer) = nth.and_then(|nth| doc.layers.get_mut(nth)) else { return };
                let was = nth.and_then(|nth| before.layers.get(nth));
                if self == Dial::Much {
                    // what hides does so wholly
                    layer.much = if layer.hides() { 100 } else { to };
                    return;
                }
                match (self, &mut layer.kind) {
                    (Dial::Large | Dial::Turned, Kind::Placed(placed)) => {
                        // its mask goes along, from how it was
                        let Some(was) = was else { return };
                        let Kind::Placed(from) = &was.kind else { return };
                        let (grows, turn) = match self {
                            Dial::Large => (f32::from(to) / 100.0 / from.scale, 0.0),
                            _ => (1.0, f32::from(to).to_radians() - from.turn),
                        };
                        let map = Map::around(placed.center(), turn, grows);
                        layer.clone_from(was);
                        layer.carry(&map);
                    }
                    (Dial::Filter, Kind::Filter(filter, set)) => {
                        *filter = FILTERS[to as usize].0;
                        *set = filter.rest();
                    }
                    (Dial::Set(of, nth), Kind::Filter(filter, set)) if *filter == of => {
                        set[nth] = to;
                    }
                    _ => {}
                }
            }
            Dial::Brush(_) | Dial::Alike | Dial::Edge | Dial::Ink(_) | Dial::Quality => {}
        }
    }

    /// Nothing comes of it as things are.
    pub fn is_idle(self, doc: &Doc, chosen: Option<usize>) -> bool {
        let layer = || doc.layers.get(chosen.or(doc.photo())?);
        match self {
            Dial::Margin | Dial::Round | Dial::Shadow => doc.stand.is_none(),
            Dial::Large | Dial::Turned => {
                !layer().is_some_and(|layer| matches!(layer.kind, Kind::Placed(_)))
            }
            Dial::Much => layer().is_none_or(|layer| layer.hides()),
            // that is made of the picture itself: for the rest there is a filter
            Dial::Tune(Knob::Sharpness) => {
                let kind = chosen.and_then(|nth| doc.layers.get(nth)).map(|layer| &layer.kind);
                matches!(kind, Some(Kind::Light(_) | Kind::Placed(_)))
            }
            _ => false,
        }
    }

    pub fn said(self, to: i16) -> String {
        match self {
            Dial::Lean => format!("{:+.1}°", f32::from(to) / 10.0).replace("+0.0", "0.0"),
            Dial::Turned | Dial::Ink(0) => format!("{to}°"),
            Dial::Set(..) if matches!(self.name(), "angle" | "turn" | "dark" | "light") => {
                format!("{to}°")
            }
            Dial::Size
            | Dial::Large
            | Dial::Much
            | Dial::Ink(_)
            | Dial::Quality
            | Dial::Brush(Bristle::Much | Bristle::Soft) => format!("{to} %"),
            Dial::Tune(knob) if knob.least() < 0 && to > 0 => format!("+{to}"),
            Dial::Tilt(_) if to > 0 => format!("+{to}"),
            _ => to.to_string(),
        }
    }

    /// Tells it from all others, for what is one step.
    pub fn kind(self) -> u32 {
        match self {
            Dial::Tune(knob) => knob as u32,
            Dial::Lean => 20,
            Dial::Size => 21,
            Dial::Look => 22,
            Dial::Ground => 23,
            Dial::Margin => 24,
            Dial::Round => 25,
            Dial::Shadow => 26,
            Dial::Much => 27,
            Dial::Large => 28,
            Dial::Turned => 29,
            Dial::Filter => 30,
            Dial::Set(_, nth) => 31 + nth as u32,
            Dial::Edge => 40,
            Dial::Alike => 41,
            Dial::Brush(_) | Dial::Ink(_) | Dial::Quality => 42,
            Dial::Tilt(nth) => 44 + nth as u32,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::tools::Tool;

    #[test]
    fn what_is_slid_to_a_place_is_seen_there() {
        for dial in Tool::ALL.into_iter().flat_map(|(tool, ..)| tool.dials()) {
            let [least, most, rest] = dial.range();
            assert!(least <= rest && rest <= most && least < most, "{dial:?}");
            assert_eq!((dial.place(least), dial.place(most)), (0.0, 1.0), "{dial:?}");
            assert_eq!(dial.at(dial.place(rest)), rest);
            for to in [least, least + (most - least) / 3, most] {
                let again = dial.at(dial.place(to));
                assert!((again - to).abs() <= 1 || again == rest, "{dial:?}: {to} {again}");
            }
        }
    }

    #[test]
    fn each_changes_its_own_and_is_read_back() {
        let of = [400.0, 300.0];
        let auto = Tune::default().with(Knob::Exposure, 11);
        let stand = Some(Stand::on(crate::stand::Ground::Sea));
        let first = Doc { stand, ..Doc::default() };
        let own = Tool::ALL.into_iter().flat_map(|(tool, ..)| tool.dials());
        for dial in own.filter(|dial| !dial.is_hand() && !dial.is_idle(&first, None)) {
            if dial == Dial::Filter {
                continue;
            }
            let mut doc = first.clone();
            let to = dial.range()[1] - 1;
            dial.slide(&first, &mut doc, (of, auto), None, to);
            assert_eq!(dial.of(&doc, None, auto), to, "{dial:?}");
            assert_ne!(doc, first);
        }
        let mut doc = Doc::default();
        Dial::Look.slide(&Doc::default(), &mut doc, (of, auto), None, 1);
        assert_eq!(doc.tune, auto);
        doc.tune = doc.tune.with(Knob::Tint, 3);
        assert_eq!(Dial::Look.of(&doc, None, auto), NONE);
        Dial::Margin.slide(&Doc::default(), &mut doc, (of, auto), None, 9);
        assert!(doc.stand.is_none() && Dial::Margin.is_idle(&doc, None));
    }

    #[test]
    fn those_of_a_layer_are_that_ones() {
        let auto = Tune::default();
        let mut doc = Doc::default();
        let filter = doc.push(Kind::Filter(Filter::Motion, Filter::Motion.rest()), None);
        let light = doc.push(Kind::Light(Tune::default()), None);
        let mut slide = |dial: Dial, nth: Option<usize>, to: i16| {
            let before = doc.clone();
            dial.slide(&before, &mut doc, ([400.0, 300.0], auto), nth, to);
            (dial.of(&doc, nth, auto), dial.of(&doc, None, auto))
        };
        assert_eq!(slide(Dial::Set(Filter::Motion, 1), Some(filter), 45).0, 45);
        assert_eq!(slide(Dial::Much, Some(filter), 30), (30, 100));
        assert_eq!(slide(Dial::Tune(Knob::Tint), Some(light), 12), (12, 0));
        assert_eq!(slide(Dial::Tune(Knob::Tint), Some(filter), 7), (7, 7), "the picture's own");
        assert_eq!(slide(Dial::Filter, Some(filter), 0).0, 0);
        assert!(Dial::Large.is_idle(&doc, Some(light)));
    }

    #[test]
    fn it_is_said_as_it_is() {
        assert_eq!(Dial::Lean.said(-25), "-2.5°");
        assert_eq!((&*Dial::Lean.said(0), &*Dial::Lean.said(13)), ("0.0°", "+1.3°"));
        assert_eq!(Dial::Tune(Knob::Tint).said(12), "+12");
        assert_eq!((&*Dial::Tune(Knob::Fade).said(12), &*Dial::Size.said(50)), ("12", "50 %"));
    }
}
