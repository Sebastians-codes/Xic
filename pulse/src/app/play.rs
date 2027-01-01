//! The game that is played: its frames a second in large thin figures, and beside them how long
//! each frame was waited for. A game that runs evenly is a thin calm line, one that does not a
//! broad ribbon, and a stutter a spike.

use std::hash::{DefaultHasher, Hash, Hasher};

use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::core::{Cx, Styled, Ui, View, Widget};
use qxtui::render::drawing::Camera;
use qxtui::render::{Anchor, TextStyle, width};
use qxtui::{Color, Rect};

use super::Pulse;
use super::head::MARGIN;
use super::ink::warmth;
use super::sketch::{At, Sketch, grain, within};
use crate::game::{Gait, Play};
use crate::words::ago;

/// Seconds that are seen of it. A little more of it is kept: it is shown a look behind.
pub const SECONDS: f32 = 10.0;
/// The shortest wait that has a height of its own, in seconds, and the longest. In between each
/// doubling is a step of the same height.
const LEAST: f32 = 1.0 / 250.0;
const LONGEST: f32 = 0.1;
/// Frames a second that have a line across.
const RATES: [u32; 3] = [30, 60, 120];
/// Units across that are one piece of the line.
const PIECE: f32 = 0.9;
/// How many pieces on each side the line is smoothed over: single frames make it tremble, and
/// how far apart they are is what the ribbon says.
const SMOOTH: usize = 5;
/// How far down the light below the line goes, in parts of the whole height.
const FALL: f32 = 0.34;
/// How dense it is so far down.
const FILL: [(f32, f32); 3] = [(0.0, 0.12), (0.4, 0.045), (1.0, 0.0)];
/// How long the band takes to open.
pub const OPENS: f32 = 0.35;

/// Frames that lie so close together that they are one place of the line, or one stutter.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Piece {
    /// Where it stands in time; a stutter in the middle of what was waited for.
    at: f64,
    /// Which piece of the time it is, none for a stutter.
    number: Option<i64>,
    many: f32,
    /// The mean wait, the shortest and the longest.
    wait: f32,
    low: f32,
    top: f32,
    /// The game was not seen right before it.
    alone: bool,
}

/// Which frames those are depends on when they were and on nothing else: the line must not
/// shimmer as it moves.
fn gather(pieces: &mut Vec<Piece>, play: &Play, every: f64) {
    pieces.clear();
    let mut alone = true;
    for frame in &play.frames {
        let Some(wait) = frame.wait else {
            alone = true;
            continue;
        };
        let stutter = play.is_stutter(wait);
        let number = (!stutter).then(|| (frame.at / every).floor() as i64);
        match pieces.last_mut().filter(|last| !stutter && last.number == number && !alone) {
            Some(last) => {
                last.many += 1.0;
                last.wait += (wait - last.wait) / last.many;
                (last.low, last.top) = (last.low.min(wait), last.top.max(wait));
            }
            None => {
                let middle = frame.at - f64::from(wait) / 2.0;
                let at = number.map_or(middle, |number| (number as f64 + 0.5) * every);
                pieces.push(Piece { at, number, many: 1.0, wait, low: wait, top: wait, alone });
            }
        }
        alone = false;
    }
}

/// A place of the line: how high the mean, the shortest and the longest wait stand there, 0 to 1.
#[derive(Clone, Copy, Debug)]
struct Spot {
    x: f32,
    heights: [f32; 3],
    wait: f32,
    stutter: bool,
    alone: bool,
}

/// The line through the pieces, each a mean of those around it up to the next stutter.
fn smooth(spots: &mut Vec<Spot>, pieces: &[Piece], x: impl Fn(f64) -> f32) {
    spots.clear();
    for (at, piece) in pieces.iter().enumerate() {
        let after = pieces[at + 1..].iter().take(SMOOTH);
        let after = after.take_while(|piece| piece.number.is_some() && !piece.alone);
        let before = (0..SMOOTH).map_while(|back| {
            let joined = pieces.get(at.checked_sub(back)?)?;
            let next = pieces.get(at.checked_sub(back + 1)?)?;
            (!joined.alone && next.number.is_some()).then_some(next)
        });
        let around = after.enumerate().chain(before.enumerate());
        let around = around.filter(|_| piece.number.is_some());
        let (mut heights, mut all) = ([0.0; 3], 0.0);
        for (off, piece) in around.map(|(off, piece)| (off + 1, piece)).chain([(0, piece)]) {
            let weight = 1.0 - (off as f32 / (SMOOTH + 1) as f32).powi(2);
            for (height, wait) in heights.iter_mut().zip([piece.wait, piece.low, piece.top]) {
                *height += self::height(wait) * weight;
            }
            all += weight;
        }
        let (stutter, alone) = (piece.number.is_none(), piece.alone);
        let heights = heights.map(|height| height / all);
        spots.push(Spot { x: x(piece.at), heights, wait: piece.wait, stutter, alone });
    }
}

/// The line without its stutters: what it goes back to after each.
fn level(spots: &[Spot]) -> impl Iterator<Item = [Spot; 2]> {
    let mut before: Option<Spot> = None;
    spots.iter().filter_map(move |spot| {
        if spot.alone {
            before = None;
        }
        if spot.stutter {
            return None;
        }
        before.replace(*spot).map(|before| [before, *spot])
    })
}

/// How high a wait stands, 0 to 1.
fn height(wait: f32) -> f32 {
    ((wait / LEAST).log2() / (LONGEST / LEAST).log2()).clamp(0.0, 1.0)
}

pub fn color(theme: &Theme, gait: Gait) -> Color {
    let warm = match gait {
        Gait::Even => 0.0,
        Gait::Uneven => 0.4,
        Gait::Stutters => 0.7,
    };
    warmth(theme, warm)
}

/// What it does instead of running, if it does not run.
pub fn rests(app: &Pulse, play: &Play) -> Option<String> {
    let last = play.frames.back().filter(|_| play.away)?;
    Some(format!("last seen {}", ago((app.look() - last.at) as f32)))
}

/// What one game is drawn with.
#[derive(Default)]
struct Band {
    sketch: Sketch,
    pieces: Vec<Piece>,
    spots: Vec<Spot>,
}

/// A band for each game, one below the other.
#[derive(Default)]
pub struct PlayView {
    bands: Vec<Band>,
    pace: f32,
    /// How large a pixel is, in units.
    pixel: f32,
}

impl Styled for PlayView {}

impl Band {
    fn draw(
        &mut self,
        app: &Pulse,
        theme: &Theme,
        play: &Play,
        ([left, right], h): (At, f32),
        [pace, pixel]: [f32; 2],
    ) {
        let (top, foot) = (0.8, h - 0.6);
        let dots = self.sketch.dots();
        for rate in RATES {
            let y = foot - height(1.0 / rate as f32) * (foot - top);
            let light = if dots { 0.45 } else { 0.22 };
            self.sketch.line([left, y], [right, y], 0.2, theme.dim, light);
        }
        let every = f64::from(if dots { 1.0 } else { PIECE } / pace);
        gather(&mut self.pieces, play, every);
        // one that is out of sight stands as it was seen last
        let last = play.frames.back().map_or(0.0, |last| last.at);
        let now = if play.away { last } else { app.shown() };
        let x = |at: f64| right - ((now - at) * f64::from(pace)) as f32;
        smooth(&mut self.spots, &self.pieces, x);
        let y = |height: f32| foot - height * (foot - top);
        let light = if play.away { 0.45 } else { 1.0 };
        // it comes out of the dark at the left
        let lit = |x: f32| light * (0.25 + 0.75 * ((x - left) / (right - left)).clamp(0.0, 1.0));
        let warm = |wait: f32| warmth(theme, play.late(wait));
        let pairs = || self.spots.windows(2).filter(|pair| !pair[1].alone);

        // how far apart the waits are, and light from the line down, which has no floor one would
        // see the edge of
        let wide = grain(pixel);
        let fall = (foot - top) * FALL;
        let columns = if dots { 0 } else { ((right - left) / wide) as usize };
        let mut ribbon = level(&self.spots).peekable();
        for column in 0..columns {
            let x = left + (column as f32 + 0.5) * wide;
            while ribbon.next_if(|[_, to]| to.x <= x).is_some() {}
            let Some([from, to]) = ribbon.peek() else { break };
            if from.x > x {
                continue;
            }
            let part = (x - from.x) / (to.x - from.x);
            let between = |from: f32, to: f32| from + (to - from) * part;
            let at = |of: usize| y(between(from.heights[of], to.heights[of]));
            let ([mean, low, high], color) =
                ([at(0), at(1), at(2)], warm(between(from.wait, to.wait)));
            // out of nothing, as the two part
            let apart = ((low - high) / 0.6).min(1.0);
            self.sketch.column(x, wide, [high, low].map(|y| (y, color, 0.17 * apart * lit(x))));
            let end = (mean + fall).min(foot);
            let down =
                FILL.map(|(depth, alpha)| (mean + (end - mean) * depth, color, alpha * lit(x)));
            self.sketch.column(x, wide, down);
        }
        let mut head = None;
        for pair in pairs() {
            let [from, to] = [&pair[0], &pair[1]];
            let Some([a, b]) =
                within([from.x, y(from.heights[0])], [to.x, y(to.heights[0])], [left, right])
            else {
                continue;
            };
            // a stutter is a peak as wide as it was long
            let worst = if from.stutter { from.wait } else { to.wait };
            let color = warm(worst);
            self.sketch.stroke(a, b, 0.45, color, 0.95 * lit(b[0]));
            head = Some((b, color));
        }
        if let Some((at, color)) = head {
            self.sketch.glow(at, 0.5, 3.0, color, 0.3 * light);
            self.sketch.disc(at, 0.7, color, light);
        }
    }

    /// Paints one game in `h` rows from `top` on. Answers how many units a second its line moves, if there is room for one.
    fn paint(
        &mut self,
        app: &Pulse,
        canvas: &mut Canvas<'_>,
        play: &Play,
        [top, h]: [i32; 2],
        pixel: f32,
    ) -> Option<f32> {
        let (theme, w) = (canvas.theme(), canvas.width());
        let units = canvas.units();
        // an empty row above, and the words below
        let [_, whole] = units.of(w, h - 2);
        self.sketch.begin(canvas);
        // smaller than the rate: that is what pulse is about
        let high = (whole * 0.66).min(16.0);
        let over = whole - 0.6 - high;
        let left = units.of(MARGIN, 0)[0];
        let fg = if play.away { theme.dim } else { color(theme, play.gait) };
        let (rate, thick) = (format!("{:.0}", play.rate), (high * 0.032).max(0.5));
        let long = self.sketch.figures(&rate, [left, over], high, thick, fg);
        // three figures have room, however many there are now
        let names = left + long.max(high * 2.1) + 14.0;
        let (from, to) = (names + 8.0, units.of(w - MARGIN, 0)[0]);
        let pace = (to - from > 40.0).then_some((to - from) / SECONDS);
        if let Some(pace) = pace {
            self.draw(app, theme, play, ([from, to], whole), [pace, pixel]);
        }
        let still = Camera { x: 0.0, y: 0.0, zoom: 1.0 };
        let sketch = self.sketch.drawn();
        canvas.drawing(Rect::new(0, top + 1, w, h - 2), sketch, still, theme.panel_bg);

        let ink = TextStyle { fg: theme.dim, bg: theme.panel_bg, bold: false };
        let foot = units.cells([left + long + 3.0, whole]);
        canvas.free_text([foot[0], top as f32 + foot[1].round()], "fps", ink, Anchor::Start);
        let mut above = f32::INFINITY;
        for rate in RATES.into_iter().rev().filter(|_| pace.is_some()) {
            let y = whole - 0.6 - height(1.0 / rate as f32) * (whole - 1.4);
            let y = top as f32 + units.cells([0.0, y])[1] + 0.5;
            // where two would touch, the calmer one stays
            if above - y >= 0.9 {
                above = y;
                let end = units.cells([from - 2.0, 0.0])[0];
                canvas.free_text([end, y], &rate.to_string(), ink, Anchor::End);
            }
        }
        Self::paint_words(app, canvas, play, top + h - 1);
        pace
    }

    /// How it runs, in words, as far as there is room.
    fn paint_words(app: &Pulse, canvas: &mut Canvas<'_>, play: &Play, y: i32) {
        let theme = canvas.theme();
        let ink = |fg, bold| TextStyle { fg, bg: theme.panel_bg, bold };
        let end = canvas.width() - MARGIN;
        let since = play.frames.back().map_or(0.0, |last| last.at) - f64::from(SECONDS);
        let (times, longest) =
            play.stutters(since).fold((0, 0.0f32), |(n, most), (_, wait)| (n + 1, most.max(wait)));
        let hot = color(theme, Gait::Stutters);
        let (at_right, fg) = match (rests(app, play), times) {
            (Some(last), _) => (last, theme.dim),
            (None, 0) => (String::new(), theme.dim),
            (None, 1) => (format!("a stutter of {:.0} ms", longest * 1e3), hot),
            (None, n) => (format!("{n} stutters, the longest {:.0} ms", longest * 1e3), hot),
        };
        let mut x = MARGIN;
        let gait = if play.away { theme.dim } else { color(theme, play.gait) };
        x += canvas.text(x, y, play.gait.name(), ink(gait, true)) + 3;
        // a long title gives way to the figures, but for a part of it
        let figures = format!("1% low {:.0}", play.low);
        let display = match play.refresh.round() {
            0.0 => String::new(),
            hertz => format!("{hertz:.0} Hz display"),
        };
        let wide = [&figures, &at_right].map(|text| width::of_text(text) + 3);
        let room = (end - x - wide[0] - wide[1]).max(16).min(end - x - wide[0]).clamp(0, 48);
        x += canvas.text(x, y, &shortened(&play.name, room), ink(theme.text, false)) + 3;
        for (text, fg, left) in [(figures, theme.text, 0), (display, theme.dim, wide[1])] {
            if !text.is_empty() && x + width::of_text(&text) + left <= end {
                x += canvas.text(x, y, &text, ink(fg, false)) + 3;
            }
        }
        if x + width::of_text(&at_right) <= end {
            canvas.text_right(y, &at_right, ink(fg, false), MARGIN);
        }
    }
}

/// As much of it as `room` columns hold, with a sign where some is missing.
pub fn shortened(text: &str, room: i32) -> String {
    if width::of_text(text) <= room {
        return text.to_owned();
    }
    let mut wide = 1;
    let fits = |c: &char| {
        wide += width::of(*c).max(0);
        wide <= room
    };
    let kept: String = text.chars().take_while(fits).collect();
    if room > 0 { kept.trim_end().to_owned() + "…" } else { String::new() }
}

impl Widget<Pulse> for PlayView {
    type Event = ();

    fn prepare(&mut self, cx: &mut Cx<'_, Pulse, ()>) {
        self.pixel = 2.0 / cx.ui.cell_pixels().w.max(1) as f32;
    }

    fn watch(&self, cx: &View<'_, Pulse>) -> u64 {
        let mut all = DefaultHasher::new();
        let away = cx.app.body.games.iter().all(|play| play.away);
        let creeps = if away { 0 } else { cx.app.steps(self.pace) };
        (cx.app.look().to_bits(), creeps).hash(&mut all);
        all.finish()
    }

    fn paint(&mut self, cx: &View<'_, Pulse>, canvas: &mut Canvas<'_>) {
        canvas.fill(cx.theme().panel_bg);
        let h = canvas.height();
        let games = cx.app.shown_games();
        let each = cx.app.for_game;
        self.bands.resize_with(games.len(), Band::default);
        for (row, (band, play)) in (0..).zip(self.bands.iter_mut().zip(games)) {
            // while it opens there is not room for all of it
            let rows = (h - row * each).min(each);
            if rows > 2 {
                let pace = band.paint(cx.app, canvas, play, [row * each, rows], self.pixel);
                self.pace = pace.unwrap_or(0.0);
            }
        }
    }
}

impl Pulse {
    /// The games that have a band: as many as there is room for, those that run first.
    fn shown_games(&self) -> Vec<&Play> {
        let mut games: Vec<&Play> = self.body.games.iter().collect();
        if games.len() > self.bands {
            games.sort_by_key(|play| play.away);
            games.truncate(self.bands);
        }
        games
    }

    /// Opens the band while a game is played, one more for each other game, and closes it after.
    pub(super) fn open_game(&mut self, ui: &mut Ui<Self>, seconds: f32) {
        let to = self.body.games.len().min(self.bands) as f32;
        let step = seconds / OPENS;
        self.opened += (to - self.opened).clamp(-step, step);
        let (whole, part) = (self.opened.floor(), self.opened.fract());
        let part = whole + part * part * (3.0 - 2.0 * part);
        let rows = (part * self.for_game as f32).round() as i32;
        let id = self.parts.play;
        if ui.style(id).is_some_and(|style| style.height != Some(rows))
            && let Some(style) = ui.style_mut(id)
        {
            style.height = Some(rows);
        }
        ui.set_collapsed(id, rows == 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::{Frame, Game};

    #[test]
    fn frames_that_lie_together_are_one_piece_with_the_longest_of_them() {
        let waits = [None, Some(0.01), Some(0.012), Some(0.04), Some(0.01), None, Some(0.02)];
        let frame = |(n, wait)| (n as f64 * 1e5, Frame { at: n as f64 * 0.1, wait, drawn: 1 });
        let frames = waits.into_iter().enumerate().map(frame).collect();
        let game = Game { name: "Quake".into(), refresh: 60.0, frames };
        let play = Play::follow_all(Vec::new(), vec![game], 0.7).remove(0);
        let mut pieces = Vec::new();
        gather(&mut pieces, &play, 0.25);
        let told: Vec<_> = pieces.iter().map(|p| (p.number, p.many, p.top, p.alone)).collect();
        let first = (Some(0), 2.0, 0.012, true);
        // the stutter stands for itself, and those around it are not mixed up with it
        let others = [(None, 1.0, 0.04, false), (Some(1), 1.0, 0.01, false)];
        assert_eq!(told, [first, others[0], others[1], (Some(2), 1.0, 0.02, true)]);
        assert!((pieces[0].wait - 0.011).abs() < 1e-6 && pieces[0].low == 0.01);
        assert!((pieces[1].at - 0.28).abs() < 1e-6, "in the middle of the wait");
    }

    #[test]
    fn a_wait_stands_higher_the_longer_it_is() {
        assert_eq!([0.0, LEAST, LONGEST, 9.0].map(height), [0.0, 0.0, 1.0, 1.0]);
        let steps = [1.0 / 120.0, 1.0 / 60.0, 1.0 / 30.0].map(height);
        assert!((steps[1] - steps[0] - (steps[2] - steps[1])).abs() < 1e-3);
    }

    #[test]
    fn a_long_title_says_that_it_was_cut() {
        let all = [(9, "Quake II"), (8, "Quake II"), (7, "Quake…"), (3, "Qu…"), (1, "…"), (0, "")];
        for (room, told) in all {
            assert_eq!(shortened("Quake II", room), told);
        }
        assert_eq!(shortened("漢字漢字", 6), "漢字…");
    }
}
