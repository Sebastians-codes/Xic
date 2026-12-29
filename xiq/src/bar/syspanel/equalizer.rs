//! The sound popup's equalizer: the curve the output is played through and
//! those to choose from, or the one that is being changed, with its bands to
//! be pulled at.

use std::sync::Arc;

use super::*;
use crate::model::EqAct;
use crate::services::eq::{self, Bands, BANDS, DB};
use crate::widgets::{mix, with_alpha};

/// So many curves are shown at a time, in rows of four.
pub const CARDS: usize = 8;
const ACROSS: u32 = 4;
const CARD_H: u32 = 56;
const CARD_GAP: u32 = 8;
/// The chosen curve, and the one that is changed.
const SHOWN_H: u32 = 76;
const GRAPH_H: u32 = 208;
/// What a graph shows, up and down: on the editor's all that bands can add up
/// to within reason, and their handles off its edges.
const SHOWN_DB: f32 = 9.0;
/// The part of a small graph's half that the highest curve takes.
const FILLS: f32 = 0.85;
const GRAPH_DB: f32 = 15.0;
/// The room around a handle, on each side.
const HANDLE: f32 = 6.0;

pub struct Shown<'a> {
    /// How far it is on, 0..=1.
    pub lit: f32,
    pub on: bool,
    pub chosen: u32,
    pub name: &'a str,
    /// How far up or down it goes, from the lowest tone to the highest.
    pub curve: &'a Arc<Vec<f32>>,
    pub cards: &'a [Card],
    pub page: usize,
    pub edit: Option<Edit<'a>>,
}

/// A curve to choose.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: u32,
    pub name: String,
    pub curve: Arc<Vec<f32>>,
}

/// The curve that is being changed.
pub struct Edit<'a> {
    pub bands: &'a Bands,
    /// The band that is picked, and what it does alone.
    pub picked: usize,
    pub alone: &'a Arc<Vec<f32>>,
    /// The one under the pointer.
    pub over: Option<usize>,
    /// The name as it is typed.
    pub naming: Option<&'a str>,
    /// All of that is selected.
    pub whole: bool,
    /// How much quieter all of it is played, in dB.
    pub quieter: f32,
    /// Delete was clicked once.
    pub sure: bool,
}

/// How many times [`CARDS`] there are.
pub fn pages(count: usize) -> usize {
    count.div_ceil(CARDS).max(1)
}

/// The graph's inside: where the lowest and the highest tone are, and the most
/// up and down.
fn plot(graph: Rect) -> Rect {
    let e = HANDLE as u32 + 2;
    Rect::new(graph.x + e, graph.y, graph.w.saturating_sub(2 * e), graph.h)
}

/// Where the band is in a plot.
pub fn handle(plot: Rect, band: eq::Band) -> (f32, f32) {
    let (h, middle) = (plot.h as f32, plot.y as f32 + plot.h as f32 / 2.0);
    (plot.x as f32 + eq::place(band.hz) * plot.w as f32, middle - band.db / GRAPH_DB * h / 2.0)
}

/// `band` pulled that far across a plot.
pub fn pulled(plot: Rect, band: eq::Band, (dx, dy): (f32, f32)) -> eq::Band {
    /// Flat is easy to find again.
    const HOLDS: f32 = 0.35;
    /// Up or down leaves the tone as it is: a hand never goes quite straight.
    const STRAIGHT: f32 = 10.0;
    let dx = dx - dx.clamp(-STRAIGHT, STRAIGHT);
    let hz = if dx == 0.0 { band.hz } else { eq::hz_at(eq::place(band.hz) + dx / plot.w.max(1) as f32) };
    let db = (band.db - dy / plot.h.max(1) as f32 * 2.0 * GRAPH_DB).clamp(-DB, DB);
    eq::Band { hz, db: if db.abs() < HOLDS { 0.0 } else { db }, ..band }
}

/// The band whose handle is nearest.
pub fn nearest(plot: Rect, bands: &Bands, (x, y): (f32, f32)) -> usize {
    let far = |i: &usize| {
        let at = handle(plot, bands[*i]);
        (at.0 - x).hypot(at.1 - y)
    };
    (0..BANDS).min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(0)
}

/// How far along its slider a width is, and back: the narrowest first.
pub fn width_frac(q: f32) -> f32 {
    ((eq::Q.1 / q).ln() / (eq::Q.1 / eq::Q.0).ln()).clamp(0.0, 1.0)
}

pub fn width_at(frac: f32) -> f32 {
    eq::Q.1 * (eq::Q.0 / eq::Q.1).powf(frac.clamp(0.0, 1.0))
}

/// A tone as it is said.
fn tone(hz: f32) -> String {
    match hz {
        ..1000.0 => format!("{hz:.0} Hz"),
        ..10_000.0 => format!("{:.2} kHz", hz / 1000.0),
        _ => format!("{:.1} kHz", hz / 1000.0),
    }
}

/// (Nothing is said to be -0.0.)
fn level(db: f32) -> String {
    let db = (db * 10.0).round() / 10.0;
    if db == 0.0 { "0.0 dB".into() } else { format!("{db:+.1} dB") }
}

/// So many octaves the middle of a band spans.
fn octaves(q: f32) -> String {
    format!("{:.1} oct", 2.0 * (1.0 / (2.0 * q)).asinh() / std::f32::consts::LN_2)
}

/// What the edges of a small graph stand for: a curve that goes further than
/// most is drawn smaller, whole.
fn shown_db(values: &[f32]) -> f32 {
    values.iter().fold(SHOWN_DB, |most, v| most.max(v.abs() / FILLS))
}

impl B<'_> {
    /// `values` in `r`, with a glow under the line where it is `lit`.
    fn contour(&mut self, rect: Rect, values: &Arc<Vec<f32>>, most: f32, width: f32, lit: f32) {
        let color = mix(N::solid(N::dim()), N::accent(), lit);
        let mut stroke = |width, line, fill| self.out.push(Item::Contour { rect, values: values.clone(), most, width, line, fill });
        if lit > 0.0 && width > 1.5 {
            stroke(width * 3.5, with_alpha(color, 0.16 * lit), [0; 4]);
        }
        stroke(width, color, with_alpha(color, 0.10 + 0.12 * lit));
    }

    /// A graph's ground, and the line of what is left as it is.
    fn ground(&mut self, r: Rect) {
        self.rect(r, N::sel_tint(), 10.0);
        self.rect(Rect::new(r.x, r.y + r.h / 2, r.w, 1), N::hover_tint(), 0.0);
    }

    /// The curve that is chosen, and the others.
    pub(super) fn equalizer(&mut self, v: &Shown) {
        const NAME: &str = "equalizer";
        const BUTTON_W: u32 = 42;
        let y = self.mark();
        self.header(NAME, Some((v.on, EqAct::On.into())), "");
        let left = self.x + self.fonts.measure(Family::Sans, &NAME.to_uppercase(), TEXT, 1.5) + 10 + TOGGLE_W + 10;
        let room = Rect::new(left, y, (self.x + self.w).saturating_sub(left + 2 * BUTTON_W + 12), ROW);
        self.text(room, v.name, if v.on { N::fg() } else { N::dim() }, TEXT, Family::Sans, 0.0, HAlign::Left);
        self.button(0, BUTTON_W, y, "new", false, EqAct::New.into());
        self.button(BUTTON_W + 6, BUTTON_W, y, "edit", false, EqAct::Edit.into());
        let r = Rect::new(self.x, self.next(SHOWN_H), self.w, SHOWN_H);
        self.ground(r);
        self.contour(r, v.curve, shown_db(v.curve), 2.0, v.lit);
        let page = v.page.min(pages(v.cards.len()) - 1);
        let shown: Vec<&Card> = v.cards.iter().skip(page * CARDS).take(CARDS).collect();
        let w = (self.w - (ACROSS - 1) * CARD_GAP) / ACROSS;
        // As high whatever page it is: what turns them stays under the pointer.
        let rows = (v.cards.len().min(CARDS) as u32).div_ceil(ACROSS);
        let top = self.next(rows * CARD_H + rows.saturating_sub(1) * CARD_GAP);
        for (i, card) in shown.into_iter().enumerate() {
            let (column, row) = (i as u32 % ACROSS, i as u32 / ACROSS);
            let r = Rect::new(self.x + column * (w + CARD_GAP), top + row * (CARD_H + CARD_GAP), w, CARD_H);
            self.card(r, card, v);
        }
        let pages = pages(v.cards.len());
        if pages > 1 {
            self.item("other curves", &format!("{}/{pages}", page + 1), false, EqAct::More.into());
        }
    }

    fn card(&mut self, r: Rect, card: &Card, v: &Shown) {
        let target = EqAct::Pick(card.id).into();
        let (chosen, hovered) = (card.id == v.chosen, self.hover == Some(target));
        let lit = if chosen { v.lit } else { 0.0 };
        self.rect(r, if hovered { N::field_tint() } else { N::sel_tint() }, 10.0);
        if chosen {
            self.rect(r, with_alpha(N::accent(), 0.08 + 0.12 * v.lit), 10.0);
        }
        self.contour(Rect::new(r.x + 8, r.y + 6, r.w - 16, r.h - 26), &card.curve, shown_db(&card.curve), 1.5, lit);
        let color = if chosen || hovered { N::fg() } else { N::dim() };
        self.text(Rect::new(r.x + 4, r.y + r.h - 20, r.w - 8, 16), &card.name, color, SMALL, Family::Sans, 0.0, HAlign::Center);
        self.hit(r, r, target);
    }

    /// The curve that is being changed: its name, its bands, and how wide the
    /// one that is picked is.
    pub(super) fn editor(&mut self, v: &Shown, e: &Edit) {
        const DONE_W: u32 = 56;
        let field = self.field();
        let name = e.naming.unwrap_or(v.name);
        let room = Rect { w: field.w - DONE_W, ..field };
        let long = self.fonts.measure(Family::Sans, name, TEXT, 0.0).min(room.w);
        if e.naming.is_some() && e.whole {
            self.rect(Rect::new(field.x - 3, field.y + 4, long + 6, ROW - 8), with_alpha(N::accent(), 0.35), 4.0);
        }
        self.text(room, name, N::fg_on(&[N::track()]), TEXT, Family::Sans, 0.0, HAlign::Left);
        if e.naming.is_some() {
            let end = field.x + long;
            self.caret(end + 1, field.y, name.is_empty());
        }
        self.button(0, DONE_W, field.y, "done", true, EqAct::Done.into());
        self.hit(Rect::new(self.x, field.y, self.w - DONE_W, ROW), field, EqAct::Name.into());

        let graph = Rect::new(self.x, self.next(GRAPH_H), self.w, GRAPH_H);
        self.bands(graph, v, e);

        let band = e.bands[e.picked];
        let y = self.next(ROW);
        let (x, w) = (self.x, self.w);
        self.text(Rect::new(x, y, 78, ROW), &tone(band.hz), N::fg(), TEXT, Family::Mono, 0.0, HAlign::Left);
        self.text(Rect::new(x + 78, y, 66, ROW), &level(band.db), N::fg(), TEXT, Family::Mono, 0.0, HAlign::Right);
        let track = Rect::new(x + 166, y + 9, (w - 166).saturating_sub(8 + 58), 6);
        self.slider(track, width_frac(band.q), (N::track(), N::accent()), y, EqAct::Width.into());
        self.text(Rect::new(x + w - 58, y, 58, ROW), &octaves(band.q), N::dim(), TEXT, Family::Mono, 0.0, HAlign::Right);

        let y = self.next(ROW);
        let delete = if e.sure { "sure?" } else { "delete" };
        self.button(w - 56, 56, y, delete, e.sure, EqAct::Delete.into());
        self.button(w - 56 - 6 - 44, 44, y, "flat", false, EqAct::Flat.into());
        let says = if e.quieter >= 0.05 { format!("played {:.1} dB quieter", e.quieter) } else { "wheel: width".into() };
        self.text(Rect::new(x + 118, y, w - 118, ROW), &says, N::dim(), SMALL, Family::Sans, 0.0, HAlign::Right);
    }

    /// The graph with a handle for each band.
    fn bands(&mut self, r: Rect, v: &Shown, e: &Edit) {
        self.ground(r);
        let plot = plot(r);
        for db in [-12.0, -6.0, 6.0, 12.0] {
            let y = handle(plot, eq::Band { hz: 1000.0, db, q: 1.0 }).1.round() as u32;
            self.rect(Rect::new(r.x, y, r.w, 1), N::sel_tint(), 0.0);
            if db.abs() > 6.0 {
                let above = if db > 0.0 { y + 1 } else { y - 15 };
                self.text(Rect::new(r.x + r.w - 40, above, 36, 14), &format!("{db:+.0}"), N::dim(), 10.0, Family::Mono, 0.0, HAlign::Right);
            }
        }
        for (hz, name) in [(100.0, "100"), (1000.0, "1k"), (10_000.0, "10k")] {
            let x = handle(plot, eq::Band { hz, db: 0.0, q: 1.0 }).0.round() as u32;
            self.rect(Rect::new(x, r.y, 1, r.h), N::sel_tint(), 0.0);
            self.text(Rect::new(x + 4, r.y + r.h - 15, 40, 14), name, N::dim(), 10.0, Family::Mono, 0.0, HAlign::Left);
        }
        let accent = N::accent();
        if e.bands[e.picked].db != 0.0 {
            let (line, fill) = (with_alpha(accent, 0.45), with_alpha(accent, 0.10));
            self.out.push(Item::Contour { rect: plot, values: e.alone.clone(), most: GRAPH_DB, width: 1.0, line, fill });
        }
        self.contour(plot, v.curve, GRAPH_DB, 2.0, v.lit);
        let mut dot = |(x, y): (f32, f32), r: f32, color| self.out.push(Item::Pill { x: x - r, y: y - r, w: 2.0 * r, h: 2.0 * r, color });
        for (i, band) in e.bands.iter().enumerate() {
            let at = handle(plot, *band);
            let (picked, over) = (i == e.picked, e.over == Some(i));
            if picked || over {
                dot(at, HANDLE + 5.0, with_alpha(accent, if over { 0.30 } else { 0.20 }));
            }
            dot(at, HANDLE, accent);
            dot(at, HANDLE - 2.0, if picked { N::on_accent() } else { N::solid(N::bar_bg()) });
        }
        self.hit(r, plot, EqAct::Graph.into());
    }
}
