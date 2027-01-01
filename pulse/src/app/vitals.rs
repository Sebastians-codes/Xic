//! The vital signs beside the heartbeat, a row each: what the other parts of the machine do now,
//! and what they did in the last seconds.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::time::Duration;

use qxtui::Color;
use qxtui::core::canvas::Canvas;
use qxtui::core::theme::Theme;
use qxtui::render::{TextStyle, width};

use super::Pulse;
use super::glide::between;
use super::head::MARGIN;
use super::ink::{pair, warmth};
use super::play;
use super::sketch::{At, Sketch, within};
use crate::body::{LOOK, Signs};
use crate::read::vitals::{Battery, Charge};
use crate::words::{bytes, pace};

const NAMES: i32 = 10;
const TRACE: i32 = 18;
const VALUE: i32 = 11;
/// All of it, with a trace in each row and without.
pub const WIDE: i32 = NAMES + TRACE + 2 * (1 + VALUE) + MARGIN;
pub const NARROW: i32 = NAMES + 2 * (1 + VALUE) + MARGIN;
/// How many seconds a trace shows.
const SECONDS: f32 = 40.0;

/// What a row draws between its name and its values.
enum Shows<'a> {
    Nothing,
    /// The last seconds: how high a value stands and how hot it is, both 0 to 1.
    Past(&'a VecDeque<f32>, fn(f32) -> f32, fn(f32) -> f32),
    /// A bar for each thread of the CPU.
    Threads,
    /// So full, and as hot.
    Full(f32, f32),
}

struct Row {
    name: Cow<'static, str>,
    values: [(String, Color); 2],
    /// The colour of the sign that each value begins with, if that has one of its own.
    signs: Option<[Color; 2]>,
}

impl Row {
    fn of(name: impl Into<Cow<'static, str>>, values: [(String, Color); 2]) -> Self {
        Self { name: name.into(), values, signs: None }
    }
}

/// Bytes a second from ten thousand to a thousand million: each step up is ten times as much, so
/// that a page being loaded is seen as well as a copy from disk to disk.
fn flow(pace: f32) -> f32 {
    ((pace / 1e4).log10() / 5.0).clamp(0.0, 1.0)
}

/// Memory is no trouble until little is left.
fn scarce(used: f32) -> f32 {
    ((used - 0.75) / 0.25).max(0.0)
}

/// A processor's degrees are none until it comes near to where it slows itself down.
fn hot(degrees: f32) -> f32 {
    ((degrees - 72.0) / 22.0).clamp(0.0, 1.0)
}

fn low(battery: Battery) -> f32 {
    let draining = battery.charge == Charge::Draining;
    if draining { (1.0 - f32::from(battery.full) / 25.0).clamp(0.0, 1.0) } else { 0.0 }
}

fn hours(left: Duration) -> String {
    let minutes = left.as_secs() / 60;
    format!("{}:{:02} h", minutes / 60, minutes % 60)
}

fn rows<'a>(signs: &'a Signs, app: &Pulse, theme: &Theme) -> Vec<(Row, Shows<'a>)> {
    let plain = |text: String| (text, theme.text);
    // one that is at rest steps back
    let told = |sign: &str, by: f32| match by {
        0.0 => (format!("{sign} 0"), theme.dim),
        by => {
            let color = theme.dim.mix(theme.text, between(by, 0.0, 2000.0));
            (format!("{sign} {}", pace(by)), color)
        }
    };
    let share = |share: f32, warm: f32| {
        let color = theme.text.mix(warmth(theme, warm), between(warm, 0.02, 0.12));
        (format!("{:.0}%", share * 100.0), color)
    };
    let degrees = |of: f32| {
        let color = theme.dim.mix(warmth(theme, hot(of)), between(hot(of), 0.02, 0.12));
        (format!("{of:.0}°"), color)
    };
    let none = || plain(String::new());

    let seen = &app.seen;
    let (cpu, memory) = (seen.cpu, seen.memory);
    let mut rows = vec![
        (
            Row::of(
                "processor",
                [share(cpu, cpu), signs.heat.map_or_else(none, |_| degrees(seen.heat))],
            ),
            Shows::Threads,
        ),
        (
            Row::of("memory", [share(memory, scarce(memory)), plain(bytes(seen.used as u64))]),
            Shows::Past(&signs.memory.trend, |used| used, scarce),
        ),
    ];
    let games = &app.body.games;
    for play in games.iter().filter(|_| app.for_game == 0).rev() {
        let color = if play.away { theme.dim } else { play::color(theme, play.gait) };
        let values = [(format!("{:.0} fps", play.rate), color), (play.gait.name().into(), color)];
        // which one it is need not be said of the only one
        let name = match games.len() {
            1 => "game".into(),
            _ => play::shortened(&play.name, NAMES - 1).into(),
        };
        rows.insert(1, (Row { name, values, signs: None }, Shows::Nothing));
    }
    let inks = pair(theme);
    let flows = [
        ("network", ["↓", "↑"], seen.network, &signs.network.trend),
        ("disk", ["r", "w"], seen.disk, &signs.disk.trend),
    ];
    rows.extend(flows.map(|(name, [into, out], now, trend)| {
        let values = [told(into, now.into), told(out, now.out)];
        let [a, b] = inks;
        let some = |ink, by| theme.dim.mix(ink, between(by, 0.0, 2000.0));
        let signs = Some([some(a, now.into), some(b, now.out)]);
        (Row { signs, ..Row::of(name, values) }, Shows::Past(trend, flow, |_| 0.0))
    }));
    rows.extend(signs.cards.iter().zip(&seen.cards).map(|(card, &[busy, heat])| {
        let Some(doing) = card.sign.now else {
            let values = [none(), ("asleep".to_owned(), theme.dim)];
            return (Row::of(card.maker, values), Shows::Nothing);
        };
        let (busy, heat) = (doing.busy.map(|_| busy), doing.heat.map(|_| heat));
        let awake = || ("awake".to_owned(), theme.dim);
        let values =
            [busy.map_or_else(awake, |busy| share(busy, busy)), heat.map_or_else(none, degrees)];
        let past = Shows::Past(&card.sign.trend, |busy| busy, |busy| busy);
        (Row::of(card.maker, values), if busy.is_some() { past } else { Shows::Nothing })
    }));
    rows.extend(signs.battery.map(|battery| {
        let full = f32::from(battery.full) / 100.0;
        let left = match (battery.left, battery.charge) {
            (Some(left), Charge::Draining) => format!("{} left", hours(left)),
            (Some(left), Charge::Filling) => format!("full {}", hours(left)),
            _ => String::new(),
        };
        let values = [share(full, low(battery)), (left, theme.dim)];
        (Row::of("battery", values), Shows::Full(full, low(battery)))
    }));
    rows
}

/// Paints them at the right, `wide` columns and as many rows as there are, the texts into
/// `canvas` and the drawings into `sketch`. `threads` is how busy each is seen to be.
pub fn paint(
    app: &Pulse,
    canvas: &mut Canvas<'_>,
    sketch: &mut Sketch,
    threads: &[f32],
    [wide, high]: [i32; 2],
) {
    let (theme, units) = (canvas.theme(), canvas.units());
    let (left, end) = (canvas.width() - wide, canvas.width() - MARGIN);
    let ink = |fg| TextStyle { fg, bg: theme.panel_bg, bold: false };
    for (y, (row, shows)) in (0..high).zip(rows(&app.body.signs, app, theme)) {
        canvas.text(left, y, &row.name, ink(theme.dim));
        for (nth, end) in [end - VALUE - 1, end].into_iter().enumerate() {
            let (text, color) = &row.values[nth];
            let x = end - width::of_text(text);
            canvas.text(x, y, text, ink(*color));
            if let Some((signs, sign)) = row.signs.zip(text.split(' ').next()) {
                canvas.text(x, y, sign, ink(signs[nth]));
            }
        }
        if wide < WIDE {
            continue;
        }
        let [from, top] = units.of(left + NAMES, y);
        let across = [from, from + (TRACE * 2) as f32];
        let down = [top + 0.5, top + units.row - 0.7];
        match shows {
            Shows::Nothing => {}
            Shows::Past(trend, height, heat) => {
                let look = |value| (height(value), warmth(theme, heat(value)));
                trace(sketch, trend, app.since_look(), [across, down], look);
            }
            Shows::Threads => bars(sketch, threads, [across, down], theme),
            Shows::Full(part, heat) => {
                let y = (down[0] + down[1]) / 2.0;
                let to = across[0] + (across[1] - across[0]) * part;
                sketch.line([across[0], y], [across[1], y], 0.25, theme.dim, 0.5);
                sketch.line([across[0], y], [to, y], 0.8, warmth(theme, heat), 0.8);
            }
        }
    }
}

/// One value for each look, the newest coming in at the right.
fn trace(
    sketch: &mut Sketch,
    trend: &VecDeque<f32>,
    since: f32,
    [across, [top, foot]]: [At; 2],
    look: impl Fn(f32) -> (f32, Color),
) {
    let [left, right] = across;
    let pace = (right - left) / SECONDS * LOOK as f32;
    let (mut newer, mut head): (Option<At>, _) = (None, None);
    for (back, &value) in trend.iter().rev().enumerate() {
        let (high, color) = look(value);
        let at = [right - (back as f32 - 1.0 + since) * pace, foot - high * (foot - top)];
        let Some(to) = newer.replace(at) else { continue };
        if let Some([from, to]) = within(at, to, across) {
            let lit = (to[0] - left) / (right - left);
            sketch.stroke(to, from, 0.42, color, 0.2 + 0.75 * lit);
            if to[0] >= right - 0.01 {
                head = Some((to, color));
            }
        }
        if at[0] <= left {
            break;
        }
    }
    if let Some((at, color)) = head {
        sketch.disc(at, 0.6, color, 1.0);
    }
}

/// As many bars as have room; where threads share one it is the busiest's.
fn bars(sketch: &mut Sketch, threads: &[f32], [across, down]: [At; 2], theme: &Theme) {
    let ([left, right], [top, foot]) = (across, down);
    let each = threads.len().div_ceil(((right - left) / 2.0) as usize).max(1);
    let step = (right - left) / threads.len().div_ceil(each).max(1) as f32;
    let step = if sketch.dots() { step.floor() } else { step };
    for (index, threads) in threads.chunks(each).enumerate() {
        let share = threads.iter().copied().fold(0.0, f32::max);
        let x = left + (index as f32 + 0.5) * step;
        let color = warmth(theme, share);
        sketch.line([x, foot], [x, top], step * 0.42, color, 0.12);
        sketch.line([x, foot], [x, foot - share * (foot - top)], step * 0.42, color, 0.95);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flow_stands_as_high_as_it_has_digits() {
        assert_eq!([0.0, 1e3, 1e4, 1e9, 1e12].map(flow), [0.0, 0.0, 0.0, 1.0, 1.0]);
        let steps = [1e5, 1e6, 1e7, 1e8].map(flow);
        assert!(steps.iter().zip([0.2, 0.4, 0.6, 0.8]).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}
