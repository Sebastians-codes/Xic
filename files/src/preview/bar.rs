//! The bar that floats on what is looked at: one for pictures, videos and songs, each with its
//! own pieces, in the same place, height and signs.
//!
//! Its body is painted into the picture it floats on, or is a picture of its own beside a
//! cover; only what is written on it is cells.

use qxtui::core::canvas::Canvas;
use qxtui::render::{Anchor, Kind as ShapeKind, Says, Shape, TextStyle};
use qxtui::{Color, Point, Rect, Size};

use super::signs::{self, Sign};
use super::stage::clock;
use super::tones::Tones;

/// What a piece of the bar is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Does {
    Previous,
    Next,
    /// Some seconds back and on.
    Back,
    On,
    Toggle,
    /// How far it is.
    At,
    Line,
    Length,
    /// How loud, beside the sign while the pointer is there.
    Loudness,
    Sound,
    Less,
    /// How large it is shown.
    Percent,
    More,
    Turn,
    Whole,
}

/// What it is the bar of, and how that stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shows {
    /// Something with a length, in seconds.
    Plays { at: f64, whole: f64, paused: bool, volume: i32, muted: bool, sound: bool },
    /// Goes round and round by itself.
    Round { paused: bool },
    /// A picture shown at so much of its size.
    Still { percent: f32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    pub does: Does,
    /// From the bar's left edge.
    pub x: i32,
    pub wide: i32,
}

/// Where its pieces are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub wide: i32,
    pub tall: i32,
    pub pieces: Vec<Piece>,
}

/// The rows of the large one and of the small one.
pub const TALL: i32 = 3;
pub const SMALL: i32 = 1;
/// The shortest line that is worth having.
const LINE: i32 = 8;
const LOUDNESS: i32 = 8;

/// A piece still to be placed: how wide, how far from the one before, and how long it stays
/// when room gets short.
type Wish = (Does, i32, i32, u8);

impl Plan {
    /// For a bar of at most `room` columns. `steps`: there are others to go to; `louder`: the
    /// pointer is at the sound. `cell` is a cell's size in pixels.
    pub fn new(shows: &Shows, room: i32, tall: i32, cell: Size, steps: bool, louder: bool) -> Self {
        use Does::*;
        let (large, sign) = (tall == TALL, 3);
        let mut wishes: Vec<Wish> = match *shows {
            Shows::Plays { whole, sound, .. } => {
                let time = clock(whole).len() as i32;
                let button = if large { 5 } else { sign };
                let mut all = vec![(Toggle, button, 0, 9)];
                if large {
                    all.insert(0, (Back, sign, 0, 1));
                    all[1].2 = 1;
                    all.push((On, sign, 1, 1));
                }
                // where both have no room the volume takes the line's, and the sign stays where
                // the pointer is
                let line = if sound && louder { 2 } else { 8 };
                all.extend([(At, time, 1 + i32::from(large), 6), (Line, LINE, 2, line)]);
                if sound && louder {
                    all.push((Loudness, LOUDNESS, 2, 7));
                } else {
                    all.push((Length, time, 2, 2));
                }
                if sound {
                    all.push((Sound, sign + i32::from(large), 1, 3));
                }
                all
            }
            Shows::Round { .. } => {
                vec![(Previous, sign, 0, 5), (Toggle, 5, 3, 9), (Next, sign, 3, 5)]
            }
            Shows::Still { .. } => vec![
                (Previous, sign, 0, 5),
                (Less, sign, 3, 7),
                (Percent, 7, 0, 6),
                (More, sign, 0, 7),
                (Next, sign, 3, 5),
                (Turn, sign, 6, 3),
            ],
        };
        let apart = match shows {
            Shows::Plays { .. } => 1,
            Shows::Round { .. } => 6,
            Shows::Still { .. } => 3,
        };
        wishes.push((Whole, sign, apart, 4));
        wishes.retain(|(does, ..)| steps || !matches!(does, Previous | Next));

        let pad = Self::ends(tall, cell);
        let needs = |wishes: &[Wish]| {
            let gaps: i32 = wishes.iter().skip(1).map(|wish| wish.2).sum();
            wishes.iter().map(|wish| wish.1).sum::<i32>() + gaps + 2 * pad
        };
        if needs(&wishes) > room {
            wishes.iter_mut().for_each(|wish| wish.2 = wish.2.min(1));
        }
        while needs(&wishes) > room {
            let first = (0..wishes.len()).min_by_key(|&n| wishes[n].3);
            match first {
                // a pair goes together
                Some(n) if wishes.len() > 1 => {
                    let rank = wishes[n].3;
                    wishes.retain(|wish| wish.3 != rank);
                }
                _ => return Self::default(),
            }
        }
        let least = needs(&wishes);
        let wide = match shows {
            Shows::Plays { .. } => room.min(if large { 66 } else { 60 }).max(least),
            _ => least,
        };
        let mut x = pad;
        let mut pieces = Vec::with_capacity(wishes.len());
        let grows = if wishes.iter().any(|wish| wish.0 == Line) { Line } else { Loudness };
        for (n, &(does, mut columns, gap, _)) in wishes.iter().enumerate() {
            x += if n > 0 { gap } else { 0 };
            if does == grows {
                columns += wide - least;
            }
            pieces.push(Piece { does, x, wide: columns });
            x += columns;
        }
        Self { wide, tall, pieces }
    }

    /// The columns at each end that its roundness takes.
    pub fn ends(tall: i32, cell: Size) -> i32 {
        let radius = tall * cell.h / 2;
        (radius + cell.w - 1) / cell.w.max(1)
    }

    pub fn is_empty(&self) -> bool {
        self.pieces.is_empty()
    }

    /// The cells of a piece of a bar that is at `at`.
    pub fn cells(&self, does: Does, at: Rect) -> Option<Rect> {
        let piece = self.pieces.iter().find(|piece| piece.does == does)?;
        Some(Rect::new(at.x + piece.x, at.y, piece.wide, at.h))
    }

    /// What is under the pointer. Half a gap belongs to the piece beside it, so there is no
    /// dead cell between two signs.
    pub fn at(&self, at: Rect, x: i32, y: i32) -> Option<Does> {
        if !at.contains(x, y) {
            return None;
        }
        let x = x - at.x;
        let far = |piece: &Piece| (piece.x - x).max(x - (piece.x + piece.wide - 1)).max(0);
        let near = self.pieces.iter().min_by_key(|piece| far(piece))?;
        (far(near) <= 1).then_some(near.does)
    }
}

/// A rounded ground in cells, for what has no picture to be painted into. Its end columns stay
/// open where the terminal draws it round; elsewhere they are filled with the rest.
pub fn pill(canvas: &mut Canvas<'_>, area: Rect, fill: Color, ground: Color, masks: Option<Size>) {
    if masks.is_none() {
        canvas.fill_rect(area, fill);
        return;
    }
    let base = Shape { kind: ShapeKind::Box, area, radius: u8::MAX, fill, ..Shape::default() };
    canvas.shape(Shape { stands: Some(ground), ..base });
    canvas.fill_rect(Rect { x: area.x + 1, w: (area.w - 2).max(0), ..area }, fill);
}

/// Paints on a canvas what is written on a bar.
pub struct Brush<'a, 'c> {
    pub canvas: &'a mut Canvas<'c>,
    /// A cell's size where signs can be drawn into them, `None` where they are characters.
    pub masks: Option<Size>,
    pub tones: Tones,
    /// What it is written on.
    pub bg: Color,
}

/// How a bar is painted.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    /// The piece under the pointer or held.
    pub over: Option<Does>,
    /// In the whole window already.
    pub whole: bool,
}

/// How loud in characters, as many as there are columns for.
const LOUD: [&str; 2] = ["▂▅▇", "▁▃▅▇"];

impl Brush<'_, '_> {
    /// The pieces of `plan` at `at`. The body is there already.
    pub fn bar(&mut self, plan: &Plan, at: Rect, shows: &Shows, way: Way) {
        for piece in &plan.pieces {
            let area = Rect::new(at.x + piece.x, at.y, piece.wide, at.h);
            self.piece(piece.does, area, shows, way);
        }
    }

    fn piece(&mut self, does: Does, area: Rect, shows: &Shows, way: Way) {
        let over = way.over == Some(does);
        let y = area.y + area.h / 2;
        let paused = match *shows {
            Shows::Plays { paused, .. } | Shows::Round { paused } => paused,
            Shows::Still { .. } => false,
        };
        let toggle = if paused { Sign::Play } else { Sign::Pause };
        match does {
            Does::Previous => self.sign(Sign::Before, area, 24, over, "←"),
            Does::Next => self.sign(Sign::After, area, 24, over, "→"),
            Does::Back => self.sign(Sign::Back, area, 28, over, "◂◂"),
            Does::On => self.sign(Sign::On, area, 28, over, "▸▸"),
            Does::Less => self.sign(Sign::Less, area, 24, over, "−"),
            Does::More => self.sign(Sign::More, area, 24, over, "+"),
            Does::Turn => self.sign(Sign::Turn, area, 26, over, "↻"),
            Does::Whole if way.whole => self.sign(Sign::Framed, area, 22, over, "⛶"),
            Does::Whole => self.sign(Sign::Whole, area, 22, over, "⛶"),
            Does::Toggle if area.h == TALL => self.button(toggle, area, over),
            Does::Toggle => {
                let plain = if paused { "▶" } else { "▐▐" };
                self.sign(toggle, area, 24, over, plain);
            }
            Does::At | Does::Length => {
                let Shows::Plays { at, whole, .. } = *shows else { return };
                let (time, ink) = match does {
                    Does::At => (at.min(whole), self.tones.text),
                    _ => (whole, self.tones.dim),
                };
                let time = clock(time);
                // the last digit stays where it is as the time gets longer
                self.write(area.right() - time.len() as i32, y, &time, ink);
            }
            Does::Line => {
                let Shows::Plays { at, whole, .. } = *shows else { return };
                let part = if whole > 0.0 { (at / whole).clamp(0.0, 1.0) } else { 0.0 };
                self.line(Rect::new(area.x, y, area.w, 1), part, over, area.h == TALL);
            }
            Does::Loudness => {
                let Shows::Plays { volume, muted, .. } = *shows else { return };
                let part = if muted { 0.0 } else { f64::from(volume) / 100.0 };
                self.line(Rect::new(area.x, y, area.w, 1), part, true, area.h == TALL);
            }
            Does::Sound => {
                let Shows::Plays { volume, muted, .. } = *shows else { return };
                let is_off = muted || volume == 0;
                let sign = if is_off { Sign::Muted } else { Sign::Sound };
                let all = LOUD[usize::from(area.w > 3)];
                let most = all.chars().count();
                let steps = if is_off { most - 1 } else { (volume as usize * most).div_ceil(100) };
                let mut plain: String = all.chars().take(steps).collect();
                let low = plain.clone();
                if is_off {
                    plain.push('×');
                }
                self.sign(sign, area, 24, over, &plain);
                if is_off && self.masks.is_none() {
                    let x = area.x + (area.w - most as i32) / 2;
                    self.write(x, area.y + area.h / 2, &low, self.tones.track);
                }
            }
            Does::Percent => {
                let Shows::Still { percent } = *shows else { return };
                let said = format!("{percent:.0}%");
                let ink = if over { self.tones.accent } else { self.tones.text };
                let at = [area.x as f32 + area.w as f32 / 2.0, y as f32];
                let style = TextStyle { fg: ink, bg: self.bg, bold: false };
                self.canvas.free_text(at, &said, style, Anchor::Middle);
            }
        }
    }

    pub fn write(&mut self, x: i32, y: i32, line: &str, fg: Color) -> i32 {
        self.canvas.text(x, y, line, TextStyle { fg, bg: self.bg, bold: false })
    }

    /// `of24` pixels of a cell 24 pixels high, in one of this height.
    fn side(cell: Size, of24: i32) -> i32 {
        (of24 * cell.h + 12) / 24
    }

    /// A round or rounded ground of `side` pixels in the middle of `area`.
    fn disc(&mut self, area: Rect, cell: Size, side: i32, radius: u8, fill: Color) {
        let part = |cells: i32, pixels: i32| {
            ((cells * pixels - side) * 8 / pixels.max(1)).clamp(0, 255) as u8
        };
        let (x, y) = (part(area.w, cell.w), part(area.h, cell.h));
        self.canvas.shape(Shape {
            kind: ShapeKind::Box,
            area,
            inset: [x, y, x, y],
            radius,
            fill,
            stands: Some(self.bg),
            ..Shape::default()
        });
    }

    fn masked(&mut self, sign: Sign, area: Rect, cell: Size, side: i32, ink: Color) {
        let mask = signs::mask(sign, side.clamp(1, 256) as u16);
        let at = [(area.w * cell.w - side) / 2, (area.h * cell.h - side) / 2];
        let at = at.map(|pixels| pixels.max(0) as i16);
        let mut mask = Shape::mask(area, Says::Written(0), mask, at, cell);
        // what covers a part of the rows around the characters, as a tooltip does, cuts the sign
        // and doesn't take it away
        mask.mask.cells = Rect { y: area.y + area.h / 2, h: 1, ..area };
        self.canvas.shape(Shape { fill: ink, ..mask });
    }

    /// A sign in the middle of `area`; `plain` where there are only characters.
    pub fn sign(&mut self, sign: Sign, area: Rect, side: i32, over: bool, plain: &str) {
        let mut ink = self.tones.text;
        if let Some(cell) = self.masks {
            let side = Self::side(cell, side).min(area.h * cell.h - 4);
            if over {
                let ground = (side + Self::side(cell, 14)).min(area.h * cell.h);
                let fill = self.bg.mix(self.tones.text, 0.12);
                self.canvas.fill_rect(area, self.bg);
                self.disc(area, cell, ground, u8::MAX, fill);
            }
            self.masked(sign, area, cell, side, ink);
        } else if over {
            ink = self.tones.accent;
        }
        if !(over && self.masks.is_some()) {
            self.canvas.fill_rect(area, self.bg);
        }
        let wide = qxtui::render::width::of_text(plain);
        debug_assert!(wide <= area.w, "{plain} runs out of its {} columns", area.w);
        self.write(area.x + (area.w - wide) / 2, area.y + area.h / 2, plain, ink);
    }

    /// The round button.
    fn button(&mut self, sign: Sign, area: Rect, over: bool) {
        let Tones { accent, on_accent, text, .. } = self.tones;
        let ground = if over { accent.mix(text, 0.25) } else { accent };
        let y = area.y + 1;
        if let Some(cell) = self.masks {
            self.canvas.fill_rect(area, self.bg);
            let side = Self::side(cell, 48).min(area.w * cell.w).min(area.h * cell.h);
            self.disc(area, cell, side, u8::MAX, ground);
            let plain = if sign == Sign::Play { " ▶ " } else { "▐ ▌" };
            self.write(area.x + 1, y, plain, on_accent);
            self.masked(sign, area, cell, Self::side(cell, 26), on_accent);
            return;
        }
        self.write(area.x, area.y, "▗▄▄▄▖", ground);
        self.canvas.fill_rect(Rect::new(area.x, y, area.w, 1), ground);
        self.write(area.x, y + 1, "▝▀▀▀▘", ground);
        let style = TextStyle { fg: on_accent, bg: ground, bold: false };
        match sign {
            Sign::Play => self.canvas.text(area.x + 2, y, "▶", style),
            _ => self.canvas.text(area.x + 1, y, "▐ ▌", style),
        };
    }

    /// A line with a knob where `part` of it is done.
    fn line(&mut self, area: Rect, part: f64, over: bool, large: bool) {
        let Tones { track, accent, text, .. } = self.tones;
        let Some(cell) = self.masks else {
            let at = (part * f64::from(area.w - 1)).round() as i32;
            for n in 0..area.w {
                let (c, ink) = match n.cmp(&at) {
                    std::cmp::Ordering::Less => ("━", accent),
                    std::cmp::Ordering::Equal => ("●", if over { accent } else { text }),
                    std::cmp::Ordering::Greater => ("━", track),
                };
                self.write(area.x + n, area.y, c, ink);
            }
            return;
        };
        self.canvas.fill_rect(area, self.bg);
        let thick = Self::side(cell, if large { 6 } else { 4 });
        let up = |side: i32| ((cell.h - side) * 8 / cell.h.max(1)).clamp(0, 255) as u8;
        let base = Shape { radius: u8::MAX, stands: Some(self.bg), ..Shape::default() };
        let inset = [0, up(thick), 0, up(thick)];
        self.canvas.shape(Shape { area, inset, fill: track, ..base });
        let side = Self::side(cell, if large { 16 } else { 12 } + if over { 4 } else { 0 });
        let side = f64::from(side) / f64::from(cell.w.max(1));
        // the knob stays within the line's ends
        let left = part * (f64::from(area.w) - side);
        let middle = left + side / 2.0;
        let played = middle.ceil() as i32;
        let rest = ((f64::from(played) - middle) * 16.0) as u8;
        let inset = [0, up(thick), rest, up(thick)];
        let done = Rect::new(area.x, area.y, played, 1);
        self.canvas.shape(Shape { area: done, inset, fill: accent, ..base });
        let (first, last) = (left.floor() as i32, (left + side).ceil() as i32);
        let high = up((side * f64::from(cell.w)).round() as i32);
        let within = |cells: f64| (cells * 16.0).round().clamp(0.0, 255.0) as u8;
        let inset =
            [within(left - f64::from(first)), high, within(f64::from(last) - left - side), high];
        let knob = Rect::new(area.x + first, area.y, last - first, 1);
        self.canvas.shape(Shape { area: knob, inset, fill: text, ..base });
    }
}

/// How far along `line` the pointer is, from 0 to 1. `px` is its column in pixels where the
/// terminal says it, and less than nothing where it does not.
pub fn along(line: Rect, at: Point, px: i32, cell: Size) -> f64 {
    let wide = f64::from(line.w.max(1));
    let x = if px >= 0 && cell.w > 0 {
        f64::from(px) / f64::from(cell.w) - f64::from(line.x)
    } else {
        // the middle of the first cell is the beginning, that of the last the end
        f64::from(at.x - line.x) * wide / (wide - 1.0).max(1.0)
    };
    (x / wide).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: Size = Size { w: 12, h: 24 };

    fn all() -> [Shows; 4] {
        let song = Shows::Plays {
            at: 3.0,
            whole: 4000.0,
            paused: false,
            volume: 80,
            muted: false,
            sound: true,
        };
        let silent = Shows::Plays {
            at: 0.0,
            whole: 9.0,
            paused: true,
            volume: 80,
            muted: false,
            sound: false,
        };
        [song, silent, Shows::Round { paused: false }, Shows::Still { percent: 25.0 }]
    }

    #[test]
    fn a_bar_leaves_out_what_matters_least_when_room_gets_short() {
        use Does::*;
        for (shows, main) in all().iter().zip([Toggle, Toggle, Toggle, Percent]) {
            for (tall, louder) in [(TALL, false), (TALL, true), (SMALL, false), (SMALL, true)] {
                let mut last = usize::MAX;
                for room in (0..90).rev() {
                    let plan = Plan::new(shows, room, tall, CELL, true, louder);
                    let seen = |does| plan.pieces.iter().any(|piece| piece.does == does);
                    assert!(plan.wide <= room && plan.pieces.len() <= last, "{plan:?}");
                    last = plan.pieces.len();
                    for (one, other) in [(Previous, Next), (Back, On), (Less, More)] {
                        assert_eq!(seen(one), seen(other), "one of a pair in {plan:?}");
                    }
                    let mut end = Plan::ends(tall, CELL);
                    for piece in &plan.pieces {
                        assert!(piece.x >= end, "{plan:?}");
                        end = piece.x + piece.wide;
                    }
                    assert!(plan.is_empty() || end + Plan::ends(tall, CELL) <= plan.wide);
                    assert!(room < 40 || seen(main), "{plan:?}");
                }
                assert_eq!(last, 0);
            }
        }
    }

    #[test]
    fn the_sign_of_the_sound_stays_under_the_pointer_as_its_volume_opens() {
        for (tall, room) in
            [TALL, SMALL].into_iter().flat_map(|tall| (0..90).map(move |n| (tall, n)))
        {
            let [shut, open] =
                [false, true].map(|louder| Plan::new(&all()[0], room, tall, CELL, true, louder));
            let at = Rect::new(0, 0, shut.wide, tall);
            if let Some(sign) = shut.cells(Does::Sound, at) {
                assert_eq!(open.cells(Does::Sound, at), Some(sign), "{room}: {open:?}");
                assert!(open.cells(Does::Loudness, at).is_some(), "{room}: {open:?}");
            }
        }
    }

    #[test]
    fn there_is_no_dead_cell_between_two_signs_that_stand_together() {
        let plan = Plan::new(&all()[3], 60, TALL, CELL, false, false);
        let at = Rect::new(10, 5, plan.wide, plan.tall);
        let (less, more) =
            (plan.cells(Does::Less, at).unwrap(), plan.cells(Does::More, at).unwrap());
        for y in at.y..at.bottom() {
            for x in less.x..more.right() {
                assert!(plan.at(at, x, y).is_some(), "{x}");
            }
        }
        assert_eq!(plan.at(at, less.x, at.y - 1), None);
        assert_eq!(plan.at(at, at.x, at.y), None);
        // with nothing else to go to there are no signs for that
        assert!(plan.cells(Does::Next, at).is_none());
    }
}
