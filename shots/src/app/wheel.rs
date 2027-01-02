//! The wheel a colour is mixed on: all hues around it, and in its middle a field for how full the
//! colour is, from left to right, and how light, from the foot up. Places are in units.

use std::f32::consts::TAU;

use desk::sketch::{Sketch, grain};
use qxtui::core::theme::Theme;
use qxtui::{Color, Rect};

use super::ink::mixed;
use crate::pixels::Rgb;

/// How far from its middle the hues begin, and how far the field reaches to each side, as parts of how
/// far all of it does.
const RING: f32 = 0.78;
const FIELD: f32 = 0.52;
/// How round the corners of the field are, in units.
const ROUND: f32 = 1.3;
const STEPS: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Ring,
    Field,
}

/// Where the knobs are: the hue in parts of a turn, and across and up the field.
pub type Knobs = [f32; 3];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    at: [f32; 2],
    reach: f32,
}

/// What has to be seen of a colour: its hue, how full it is and how light, as [`mixed`] has it, by the
/// place on the field that has it.
pub fn knobs([turn, full, light]: [i16; 3]) -> Knobs {
    let (full, light) = (f32::from(full) / 100.0, f32::from(light) / 100.0);
    let up = light + full * light.min(1.0 - light);
    // in the dark it is where it would be if there was some light
    let across = if up > 0.001 { 2.0 * (1.0 - light / up) } else { 2.0 * full / (1.0 + full) };
    [f32::from(turn) / 360.0, across.clamp(0.0, 1.0), up]
}

/// The colour at a place on the field, of some hue.
fn at_field(turn: i16, [across, up]: [f32; 2]) -> [i16; 3] {
    let light = up * (1.0 - across / 2.0);
    let room = light.min(1.0 - light);
    let full = if room > 0.001 { (up - light) / room } else { across / (2.0 - across) };
    let parts = |of: f32| (of.clamp(0.0, 1.0) * 100.0).round() as i16;
    [turn, parts(full), parts(light)]
}

/// The same as it is seen: no finer than the eye is where whole parts of 100 would show as steps.
fn seen([turn, across, up]: Knobs) -> Rgb {
    let pure = mixed([(turn * 360.0) as i16 % 360, 100, 50]);
    pure.map(|part| {
        let part = 255.0 + (f32::from(part) - 255.0) * across;
        (part * up + 0.5) as u8
    })
}

fn color([r, g, b]: Rgb) -> Color {
    Color::rgb(r, g, b)
}

impl Wheel {
    /// As large as it can be in some cells, of which one is `row` units high.
    pub fn of(area: Rect, row: f32) -> Self {
        let (wide, high) = (area.w as f32 * 2.0, area.h as f32 * row);
        let at = [area.x as f32 * 2.0 + wide / 2.0, area.y as f32 * row + high / 2.0];
        Self { at, reach: wide.min(high) / 2.0 - 0.5 }
    }

    /// What of it one takes hold of there. What lies between the hues and the field is of the field.
    pub fn grip(&self, [x, y]: [f32; 2]) -> Option<Grip> {
        match (x - self.at[0]).hypot(y - self.at[1]) / self.reach {
            far if far > 1.1 => None,
            far if far > RING - 0.03 => Some(Grip::Ring),
            _ => Some(Grip::Field),
        }
    }

    /// What a colour becomes as the hand that has hold of it is there.
    pub fn pulled(&self, grip: Grip, of: [i16; 3], [x, y]: [f32; 2]) -> [i16; 3] {
        let [x, y] = [x - self.at[0], y - self.at[1]];
        match grip {
            Grip::Ring => {
                let turn = x.atan2(-y).rem_euclid(TAU) / TAU;
                [(turn * 360.0).round() as i16 % 360, of[1], of[2]]
            }
            Grip::Field => {
                let side = 2.0 * FIELD * self.reach;
                let place = [x / side + 0.5, 0.5 - y / side].map(|part| part.clamp(0.0, 1.0));
                at_field(of[0], place)
            }
        }
    }

    /// Where the knobs are, that of the hue first.
    pub fn places(&self, [turn, across, up]: Knobs) -> [[f32; 2]; 2] {
        let side = 2.0 * FIELD * self.reach;
        let field = [self.at[0] + (across - 0.5) * side, self.at[1] + (0.5 - up) * side];
        [self.around(turn), field]
    }

    fn around(&self, turn: f32) -> [f32; 2] {
        let (sin, cos) = (turn * TAU).sin_cos();
        let far = self.reach * (1.0 + RING) / 2.0;
        [self.at[0] + far * sin, self.at[1] - far * cos]
    }

    /// The colour that is seen at a place, where it is drawn with letters.
    pub fn seen(&self, [x, y]: [f32; 2], [turn, ..]: Knobs) -> Option<Rgb> {
        let [x, y] = [(x - self.at[0]) / self.reach, (y - self.at[1]) / self.reach];
        if (RING..=1.0).contains(&x.hypot(y)) {
            let turn = x.atan2(-y).rem_euclid(TAU) / TAU;
            return Some(mixed([(turn * 360.0) as i16 % 360, 100, 50]));
        }
        let place = [x, -y].map(|side| side / FIELD / 2.0 + 0.5);
        let is_in = place.iter().all(|part| (0.0..=1.0).contains(part));
        is_in.then(|| seen([turn, place[0], place[1]]))
    }

    /// Draws it, where a pixel is `pixel` units wide: `held` is what the hand has of it.
    pub fn draw(
        &self,
        marks: &mut Sketch,
        theme: &Theme,
        pixel: f32,
        knobs: Knobs,
        held: Option<Grip>,
    ) {
        let thick = self.reach * (1.0 - RING);
        // it begins and ends below its knob: where it closes would be seen as it fades in
        let along = |step: i32| (knobs[0] + step as f32 / STEPS as f32).fract();
        let hue = |step: i32| color(mixed([(along(step) * 360.0) as i16 % 360, 100, 50]));
        let place = |step: i32| self.around(along(step));
        marks.stroke(place(0), place(0), thick, hue(0), 1.0);
        for step in 1..=STEPS {
            marks.stroke(place(step - 1), place(step), thick, hue(step), 1.0);
        }
        self.draw_field(marks, pixel, knobs[0]);
        let [ring, field] = self.places(knobs);
        let pure = mixed([(knobs[0] * 360.0) as i16 % 360, 100, 50]);
        for (at, of, grip) in [(ring, pure, Grip::Ring), (field, seen(knobs), Grip::Field)] {
            let round = thick * if held == Some(grip) { 0.62 } else { 0.52 };
            // on what is light it is seen by its shadow, and on what is dark by its edge
            marks.glow(at, round, 1.2, Color::rgb(0, 0, 0), 0.55);
            marks.disc(at, round, theme.text.mix(Color::rgb(255, 255, 255), 0.7), 1.0);
            marks.disc(at, round - 0.45, color(of), 1.0);
        }
    }

    fn draw_field(&self, marks: &mut Sketch, pixel: f32, turn: f32) {
        let half = FIELD * self.reach;
        let (left, foot, side) = (self.at[0] - half, self.at[1] + half, 2.0 * half);
        let fine = grain(pixel);
        let many = (side / fine) as usize;
        for column in 0..many {
            let along = (column as f32 + 0.5) * fine;
            let in_corner = (ROUND - along.min(many as f32 * fine - along)).max(0.0);
            let off = ROUND - (ROUND * ROUND - in_corner * in_corner).sqrt();
            let at = |up: f32| ([left + along, foot - side * up], along / side, up);
            let (low, high) = (off / side, 1.0 - off / side);
            let mut before = None;
            for step in 0..=6 {
                let (place, across, up) = at(high + (low - high) * step as f32 / 6.0);
                let ink = color(seen([turn, across.min(1.0), up]));
                // a little wider than it is, so that nothing of the ground shows between two
                marks.stroke(before.unwrap_or(place), place, fine * 1.5, ink, 1.0);
                before = Some(place);
            }
        }
    }
}

/// So much further on towards another hue, the shorter way around.
pub fn nearer(seen: f32, to: f32, part: f32) -> f32 {
    let off = (to - seen + 0.5).rem_euclid(1.0) - 0.5;
    if off.abs() < 0.001 { to } else { (seen + off * part).rem_euclid(1.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wheel() -> Wheel {
        Wheel::of(Rect::new(3, 5, 20, 10), 4.0)
    }

    #[test]
    fn a_knob_is_where_the_hand_let_it_go() {
        let wheel = wheel();
        let mut of = [0, 100, 50];
        for turn in (0..360).step_by(7) {
            let to = wheel.around(turn as f32 / 360.0);
            assert_eq!(wheel.grip(to), Some(Grip::Ring));
            of = wheel.pulled(Grip::Ring, of, to);
            assert_eq!(of, [turn, 100, 50]);
        }
        for across in 0..=10 {
            for up in 0..=10 {
                let meant = [0.4, across as f32 / 10.0, up as f32 / 10.0];
                let to = wheel.places(meant)[1];
                assert_eq!(wheel.grip(to), Some(Grip::Field));
                let of = wheel.pulled(Grip::Field, [144, 50, 50], to);
                let is = knobs(of);
                // all that is white is one place
                let far = [0, 1, 2].map(|nth| (is[nth] - meant[nth]).abs());
                assert!(far.iter().all(|far| *far < 0.06), "{meant:?}: {of:?} {is:?}");
                let (seen, mixed) = (seen(meant), mixed(of));
                let off = (0..3).map(|nth| seen[nth].abs_diff(mixed[nth])).max();
                assert!(off <= Some(4), "{meant:?}: {seen:?} {mixed:?}");
            }
        }
    }

    #[test]
    fn it_is_a_wheel_and_no_more() {
        let wheel = wheel();
        let Wheel { at: [x, y], reach } = wheel;
        assert!(wheel.grip([x + reach * 1.2, y]).is_none());
        assert_eq!(wheel.grip([x, y]), Some(Grip::Field));
        // red is at the top, and its hues go round as a clock does
        assert_eq!(wheel.seen([x, y - reach * 0.9], [0.0; 3]), Some([255, 0, 0]));
        let [r, g, b] = wheel.seen([x + reach * 0.9, y], [0.0; 3]).unwrap();
        assert!(g == 255 && r > 100 && b < 10, "{r} {g} {b}");
        // the field has the hue that is chosen at its upper right, white beside that, black below
        let corner = |x_to: f32, y_to: f32| {
            let half = FIELD * reach * 0.99;
            wheel.seen([x + x_to * half, y + y_to * half], [2.0 / 3.0, 0.0, 0.0]).unwrap()
        };
        assert!(corner(1.0, -1.0)[2] > 245 && corner(1.0, -1.0)[0] < 10);
        assert!(corner(-1.0, -1.0).iter().all(|part| *part > 245));
        assert!(corner(1.0, 1.0).iter().chain(&corner(-1.0, 1.0)).all(|part| *part < 10));
        assert_eq!(wheel.seen([x + reach * 0.7, y], [0.0; 3]), None);
        // outside of the field the hand has what is nearest
        let far = wheel.pulled(Grip::Field, [240, 0, 0], [x + 100.0, y - 100.0]);
        assert_eq!(far, [240, 100, 50]);
    }

    #[test]
    fn a_hue_goes_the_shorter_way_around() {
        let mut seen = 0.95;
        for _ in 0..60 {
            let next = nearer(seen, 0.05, 0.3);
            assert!(!(0.06..0.94).contains(&next), "{next}");
            seen = next;
        }
        assert_eq!(seen, 0.05);
        assert!((nearer(0.2, 0.4, 0.5) - 0.3).abs() < 0.001);
    }
}
