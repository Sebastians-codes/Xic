//! The small pictures one chooses from: this very picture in each look, and on each ground.

use qxtui::Size;
use qxtui::core::{Picture, Ui};
use qxtui::terminal::pictures::{Format, Still};

use super::dial::{Dial, look};
use super::{Msg, Shots};
use crate::base::{Base, Care};
use crate::draw::{Sheet, from_box};
use crate::filter::{FILTERS, Filter, Set};
use crate::history::Doc;
use crate::layers::Kind;
use crate::pixels::Pixels;
use crate::scene::{Scene, kept};
use crate::stand::{GROUNDS, Stand};
use crate::tune::{LOOKS, Tune, Tuner};
use crate::view::{View, sides};

/// How round their corners are, in pixels.
const ROUND: f32 = 6.0;

/// What they are made of: the same is not made twice.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    dial: Dial,
    doc: Doc,
    /// The pixels each has.
    room: Size,
}

#[derive(Default)]
pub struct Small {
    /// Those that are there.
    pub of: Option<(Made, Vec<Picture>)>,
    /// Those that are on their way.
    asked: Option<Made>,
}

impl Small {
    /// The `nth` of a dial, of whatever it was made.
    pub fn get(&self, dial: Dial, nth: usize) -> Option<&Picture> {
        self.of.as_ref().filter(|(made, _)| made.dial == dial)?.1.get(nth)
    }

    /// They were made. Those that are not wanted any more go.
    pub fn take(&mut self, ui: &mut Ui<Shots>, made: Made, of: Vec<Still>) {
        if self.asked.as_ref() == Some(&made) {
            self.asked = None;
            self.of = Some((made, of.into_iter().map(|still| ui.picture(still)).collect()));
        }
    }
}

impl Shots {
    /// Has those of a dial made, each of `room` pixels, where others are there or none.
    pub fn want_small(&mut self, ui: &mut Ui<Self>, dial: Dial, room: Size) {
        let Ok(base) = &self.base else { return };
        let now = &self.history.now;
        // what they don't show does not change them
        let mut doc = Doc { shape: now.shape, cut: now.cut, ..Doc::default() };
        if dial == Dial::Ground {
            doc.tune = now.tune;
        }
        for mark in now.hidden() {
            doc.push(Kind::Mark(mark.clone()), None);
        }
        let made = Made { dial, doc, room };
        let is_there = self.small.of.as_ref().is_some_and(|(there, _)| *there == made);
        let is_in_hand = self.history.before().is_some();
        if is_there || is_in_hand || self.small.asked.is_some() || room.w < 8 || room.h < 8 {
            return;
        }
        self.small.asked = Some(made.clone());
        let (base, auto) = (base.clone(), self.auto);
        ui.spawn(move |_| {
            let of = make(&base, &made, auto);
            let of = of.iter().map(still).collect();
            Msg::Small(made, of)
        });
    }
}

pub fn still(of: &Pixels) -> Still {
    let bytes = of.of.iter().flat_map(|pixel| pixel.rotate_left(8).to_be_bytes());
    let size = Size::new(of.w as i32, of.h as i32);
    Still::pixels(size, Format::Rgba, bytes.collect::<Vec<u8>>())
}

fn make(base: &Base, Made { dial, doc, room }: &Made, auto: Tune) -> Vec<Pixels> {
    let [w, h] = [room.w as usize, room.h as usize];
    if *dial == Dial::Look {
        let plain = filling(base, doc, [w, h]);
        let all = [[0.0; 2], [w as f32, h as f32]];
        let made = (0..LOOKS.len()).map(|nth| {
            let mut of = plain.clone();
            let mut sheet = Sheet { w, h, of: &mut of.of };
            if let Some(tuner) = Tuner::new(look(nth, auto)) {
                tuner.lay(&mut sheet, all);
            }
            rounded(&mut sheet, ROUND);
            of
        });
        return made.collect();
    }
    if *dial == Dial::Filter {
        let of = Base::new(filling(base, doc, [w, h]));
        let made = FILTERS.iter().map(|(filter, ..)| {
            let mut out = of.whole().0.clone();
            let mut sheet = Sheet { w, h, of: &mut out.of };
            filter.lay(shown_by(*filter), &mut sheet, View::PLAIN, of.area());
            rounded(&mut sheet, ROUND);
            out
        });
        return made.collect();
    }
    let made = GROUNDS.iter().map(|(_, ground)| {
        let Some(ground) = *ground else {
            let mut of = filling(base, doc, [w, h]);
            rounded(&mut Sheet { w, h, of: &mut of.of }, ROUND);
            return of;
        };
        let stand = Stand { margin: 60, round: 60, ..Stand::on(ground) };
        // so large that with its margin it fills the room
        let inner = |by: f32| [w as f32 - 2.0 * by, h as f32 - 2.0 * by];
        let margin = (1..w.min(h) / 2)
            .map(|by| by as f32)
            .find(|by| stand.margin(inner(*by)) <= *by)
            .unwrap_or(1.0);
        let [iw, ih] = inner(margin).map(|side| side.max(1.0) as usize);
        let of = Base::new(filling(base, doc, [iw, ih]));
        let on = Doc { stand: Some(stand), ..Doc::default() };
        let view = View { scale: 1.0, at: [-margin; 2] };
        let mut out = Pixels::clear(w, h);
        let mut sheet = Sheet { w, h, of: &mut out.of };
        of.lay(&mut sheet, view, Care::Still);
        Scene { base: &of, doc: &on, fonts: None }.lay_stand(&mut sheet, view);
        rounded(&mut sheet, ROUND);
        out
    });
    made.collect()
}

/// The middle of the picture, as much of it as fills the room.
fn filling(base: &Base, doc: &Doc, [w, h]: [usize; 2]) -> Pixels {
    let area = kept([[0.0; 2], doc.shape.size(base.size())], doc.cut);
    let [wide, high] = sides(area);
    let scale = (w as f32 / wide).max(h as f32 / high);
    let middle = [0, 1].map(|side| (area[0][side] + area[1][side]) / 2.0);
    let view = View::around_free(middle, scale, [w as f32, h as f32]);
    let over = (!doc.shape.is_plain()).then(|| base.made_over(doc.shape, 0, Some(scale)));
    let base = over.as_ref().unwrap_or(base);
    let mut out = Pixels::clear(w, h);
    let mut sheet = Sheet { w, h, of: &mut out.of };
    // from so far, the means of means are as good and come at once
    base.lay(&mut sheet, view, Care::Quick);
    Scene { base, doc, fonts: None }.finish_ground(&mut sheet, view);
    out
}

/// What a filter is set to where it is shown on something so small: there it has to do more, as what it
/// does is for its size.
fn shown_by(filter: Filter) -> Set {
    let mut set = filter.rest();
    for (to, (name, [_, most, rest])) in set.iter_mut().zip(filter.slides()) {
        if matches!(*name, "size" | "length" | "much") {
            *to = rest + (most - rest) * 3 / 4;
        }
    }
    set
}

fn rounded(sheet: &mut Sheet<'_>, round: f32) {
    let all = [[0.0; 2], [sheet.w as f32, sheet.h as f32]];
    for (nth, pixel) in sheet.of.iter_mut().enumerate() {
        let at = [nth % sheet.w, nth / sheet.w].map(|v| v as f32 + 0.5);
        let seen = (0.5 - from_box(at, all, round)).clamp(0.0, 1.0);
        if seen < 1.0 {
            let alpha = ((*pixel >> 24) as f32 * seen) as u32;
            *pixel = *pixel & 0x00ff_ffff | alpha << 24;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pixels::word;

    #[test]
    fn there_is_one_for_each_and_each_is_another() {
        let of = (0..300 * 200).map(|at| word([(at % 300 / 2) as u8 + 40, 90, 60], 255)).collect();
        let base = Base::new(Pixels { w: 300, h: 200, of });
        let all = [
            (Dial::Look, LOOKS.len()),
            (Dial::Ground, GROUNDS.len()),
            (Dial::Filter, FILTERS.len()),
        ];
        for (dial, many) in all {
            let made = Made { dial, doc: Doc::default(), room: Size::new(60, 48) };
            let auto = crate::tune::auto(base.small());
            let all = make(&base, &made, auto);
            assert_eq!(all.len(), many);
            for (nth, one) in all.iter().enumerate() {
                assert_eq!((one.w, one.h, one.of[0] >> 24), (60, 48, 0), "its corner is round");
                assert!(all[nth + 1..].iter().all(|other| other != one), "{dial:?} {nth}");
                let middle = one.of[24 * 60 + 30];
                assert!(middle >> 24 == 255, "the picture is in the middle");
            }
        }
    }
}
