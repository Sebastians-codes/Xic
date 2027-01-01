//! A value over time as a curve with light under it, as the graph of the rate has it.

use qxtui::Color;

use super::past::{BEND, FILL, bend, slopes};
use super::sketch::{At, Sketch, grain};

/// Units across from one value to the next, at least.
const FINE: f32 = 1.2;

/// How many values a curve has room for, over so many minutes.
pub fn points(wide: f32, minutes: f64) -> usize {
    ((wide / FINE).round() as usize).min(minutes.ceil() as usize + 1).max(2)
}

/// The mean of what lies around each of `count` moments between two, `None` where nothing does.
pub fn spread(
    values: impl Iterator<Item = (f64, f32)>,
    [from, to]: [f64; 2],
    count: usize,
) -> Vec<Option<f32>> {
    let mut sums = vec![(0.0f32, 0u32); count];
    let step = ((to - from) / (count - 1).max(1) as f64).max(1e-3);
    for (at, value) in values {
        let place = ((at - from) / step).round();
        if (0.0..count as f64).contains(&place) {
            let (sum, many) = &mut sums[place as usize];
            (*sum, *many) = (*sum + value, *many + 1);
        }
    }
    sums.into_iter().map(|(sum, many)| (many > 0).then(|| sum / many as f32)).collect()
}

/// The highest of what lies in each `every` seconds from a time on.
pub fn tops(
    values: impl Iterator<Item = (f64, f32)>,
    from: f64,
    every: f64,
    count: usize,
) -> Vec<Option<f32>> {
    let mut tops = vec![None; count];
    for (at, value) in values.filter(|(at, _)| *at >= from) {
        if let Some(top) = tops.get_mut(((at - from) / every) as usize) {
            *top = Some(top.map_or(value, |top: f32| top.max(value)));
        }
    }
    tops
}

/// A value over time: how far across each point lies, which may be beyond an end, and how high it
/// is, 0 to 1. Where nobody knows there is none.
pub type Points = [(f32, Option<f32>)];

/// How a curve is drawn.
pub struct Ink<'a> {
    /// The colour of a height.
    pub color: &'a dyn Fn(f32) -> Color,
    /// How much of it is seen at a place across.
    pub light: &'a dyn Fn(f32) -> f32,
    /// There is light under it. Else it is only a line, and a fainter one.
    pub fills: bool,
    /// How large a pixel is, in units.
    pub pixel: f32,
}

/// Draws what of it lies between two corners.
pub fn draw(
    sketch: &mut Sketch,
    [[left, top], [right, foot]]: [At; 2],
    points: &Points,
    ink: &Ink<'_>,
) {
    let Ink { light, fills, pixel, .. } = *ink;
    let y = |value: f32| foot - value.clamp(0.0, 1.0) * (foot - top);
    let color = |y: f32| (ink.color)((foot - y) / (foot - top));
    let line: Vec<At> = points.iter().map(|(x, value)| [*x, y(value.unwrap_or(0.0))]).collect();
    // nothing leads to it from the one before
    let alone = |at: usize| points[at].1.is_none() || at > 0 && points[at - 1].1.is_none();
    let steep = slopes(&line, alone);
    let dots = sketch.dots();
    let between = |at: usize, x: f32| {
        let ([from, a], [to, b]) = (line[at], line[at + 1]);
        bend((x - from) / (to - from), to - from, [a, b], [steep[at], steep[at + 1]])
    };
    let wide = grain(pixel);
    let columns = if dots || !fills { 0 } else { ((right - left) / wide) as usize };
    let mut at = 0;
    for column in 0..columns {
        let x = left + (column as f32 + 0.5) * wide;
        while line.get(at + 1).is_some_and(|next| next[0] <= x) {
            at += 1;
        }
        if at + 1 >= line.len() {
            break;
        }
        if line[at][0] > x || alone(at + 1) {
            continue;
        }
        let y = between(at, x);
        let fill = FILL.map(|(depth, alpha)| (y + (foot - y) * depth, alpha * light(x)));
        sketch.column(x, wide, fill.map(|(y, alpha)| (y, color(y), alpha)));
    }
    let [thick, strong] = if fills { [0.45, 0.95] } else { [0.3, 0.6] };
    for at in 0..line.len().saturating_sub(1) {
        let [from, to] = [line[at][0].max(left), line[at + 1][0].min(right)];
        if alone(at + 1) || to <= from {
            continue;
        }
        let bends = ((to - from) / BEND[usize::from(dots)]).ceil().max(1.0) as i32;
        let mut last = [from, between(at, from)];
        for bend in 1..=bends {
            let x = from + (to - from) * bend as f32 / bends as f32;
            let next = [x, between(at, x)];
            sketch.stroke(last, next, thick, color(next[1]), strong * light(last[0]));
            last = next;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lies_around_a_moment_is_one_value_and_a_gap_stays_one() {
        let values = [(0.0, 1.0), (4.0, 3.0), (6.0, 5.0), (30.0, 7.0), (99.0, 1.0)];
        let spread = spread(values.into_iter(), [0.0, 30.0], 4);
        assert_eq!(spread, [Some(2.0), Some(5.0), None, Some(7.0)]);
    }

    #[test]
    fn a_curve_has_no_more_points_than_minutes() {
        assert_eq!(points(120.0, 1440.0), 100);
        assert_eq!(points(120.0, 9.5), 11);
        assert_eq!(points(120.0, 0.0), 2);
    }
}
