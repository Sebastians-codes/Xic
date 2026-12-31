//! Where the rings' middle tells of what is pointed at. Everything is placed from the rings'
//! centre, not from whole cells, so that it stands in the middle to the pixel.

use super::ink::{figures, width_of};
use qxtui::{Rect, Size};

/// The rows of the lines, counted from the centre; the large figures take the two after the
/// name's. The rings have an odd number of rows, so these are whole rows of the screen.
pub(super) const NAME: f64 = -2.5;
pub(super) const SHARE: f64 = 0.5;
pub(super) const FILES: f64 = 1.5;
const FIGURES: f64 = -0.5;
/// How much lower the last line stands: type sits high in its cell, so lines set evenly by
/// their cells would have their ink above the centre.
pub(super) const SETTLE: f64 = 1.0 / 12.0;
/// The row of a line that has the middle to itself.
pub(super) const ALONE: f64 = -0.5;

/// The row nearest to a height, as a free text takes it.
fn nearest(at: f64) -> f64 {
    (at + 0.5).floor()
}

/// The cells that `columns` of text `row` rows from the centre of `chart` are written in. The
/// picture is left out there and nowhere else: a line that stands between two rows hangs over
/// cells of the picture too, and shows through its open middle.
pub(super) fn cells(chart: Rect, row: f64, columns: i32) -> Rect {
    let middle = |from: i32, length: i32| f64::from(from) + f64::from(length) / 2.0;
    let left = nearest(middle(chart.x, chart.w) - f64::from(columns) / 2.0);
    let top = nearest(middle(chart.y, chart.h) + row);
    Rect::new(left as i32, top as i32, columns, 1)
}

/// How many columns a line `row` rows from the centre may have, so that both it and the cells
/// it is written in lie in the circle of `radius` pixels.
pub(super) fn room(radius: f64, cell: Size, row: f64) -> i32 {
    // the centre is half way down a row
    let written = nearest(row + 0.5) - 0.5;
    let far = |row: f64| row.abs().max((row + 1.0).abs());
    let half = half_width(radius, far(row).max(far(written)) * f64::from(cell.h));
    // the cells may lie half a one to the side
    ((2.0 * half / f64::from(cell.w)) as i32 - 1).max(0)
}

/// Whether `cells` lie in the circle of `radius` pixels around the centre of `chart`.
pub(super) fn holds(radius: f64, cell: Size, chart: Rect, cells: Rect) -> bool {
    let far = |centre: f64, from: i32, length: i32| {
        (centre - f64::from(from)).max(f64::from(from + length) - centre)
    };
    let x = far(f64::from(chart.x) + f64::from(chart.w) / 2.0, cells.x, cells.w);
    let y = far(f64::from(chart.y) + f64::from(chart.h) / 2.0, cells.y, cells.h);
    (x * f64::from(cell.w)).hypot(y * f64::from(cell.h)) <= radius
}

/// Half the width of a circle, `away` from its centre.
fn half_width(radius: f64, away: f64) -> f64 {
    (radius * radius - away * away).max(0.0).sqrt()
}

/// The large figures, as a picture for the cells of `area`.
pub(super) struct Large {
    /// In cells from the picture of the rings' top left corner.
    pub area: Rect,
    pub size: Size,
    pub pixels: Vec<u8>,
}

/// `line` large, its ink centred on the middle two rows around `centre`, a point of the
/// rings' picture. None where the circle of `radius` leaves its cells too little room.
pub(super) fn large(
    line: &str,
    colour: [u8; 3],
    (cx, cy): (f64, f64),
    cell: Size,
    radius: f64,
) -> Option<Large> {
    let (cw, ch) = (f64::from(cell.w), f64::from(cell.h));
    let top = (cy / ch + FIGURES - 1.0 + 0.01).floor() as i32;
    let end = (cy / ch + FIGURES + 1.0 - 0.01).ceil() as i32;
    let away = (cy - f64::from(top) * ch).max(f64::from(end) * ch - cy);
    let most = half_width(radius, away);
    // as tall as whole cells around it have room in the circle
    let (tall, left, right) = (0..)
        .map(|less| ch * 1.36 - f64::from(less))
        .take_while(|&tall| tall >= ch * 0.9)
        .find_map(|tall| {
            let half = width_of(line, tall) / 2.0 + 1.0;
            let (left, right) = (((cx - half) / cw).floor(), ((cx + half) / cw).ceil());
            let fits = cx - left * cw <= most && right * cw - cx <= most;
            fits.then_some((tall, left as i32, right as i32))
        })?;
    let area = Rect::new(left, top, right - left, end - top);
    let size = Size::new(area.w * cell.w, area.h * cell.h);
    let at = (cx - f64::from(left * cell.w), cy + FIGURES * ch - f64::from(top * cell.h));
    let pixels = figures(line, tall, (size.w, size.h), at, colour);
    Some(Large { area, size, pixels })
}

/// `name` in at most `wide` cells, its cut end marked.
pub(super) fn fitted(name: &str, wide: i32) -> String {
    let columns = |c| qxtui::render::width::of(c);
    if name.chars().map(columns).sum::<i32>() <= wide {
        return name.to_owned();
    }
    if wide <= 0 {
        return String::new();
    }
    let mut used = 1;
    let kept = name.chars().take_while(|&c| {
        used += columns(c);
        used <= wide
    });
    kept.chain(['…']).collect()
}

/// The parts of `whole` that no hole covers, to draw a picture around text.
pub(super) fn around(whole: Rect, holes: &[Rect]) -> Vec<Rect> {
    let mut parts: Vec<Rect> = Vec::new();
    // the parts of the row above, that the same gaps in this one make taller
    let mut above = 0;
    for y in whole.y..whole.y + whole.h {
        let mut taken: Vec<(i32, i32)> = holes
            .iter()
            .filter(|h| y >= h.y && y < h.y + h.h && h.w > 0)
            .map(|h| (h.x, h.x + h.w))
            .collect();
        taken.sort_unstable();
        let mut from = whole.x;
        let mut row = Vec::new();
        for (left, right) in taken.into_iter().chain([(whole.x + whole.w, i32::MAX)]) {
            if left > from {
                row.push(Rect::new(from, y, left.min(whole.x + whole.w) - from, 1));
            }
            from = from.max(right);
        }
        let start = parts.len() - above;
        let same = row.len() == above
            && parts[start..].iter().zip(&row).all(|(a, b)| (a.x, a.w) == (b.x, b.w));
        if same {
            parts[start..].iter_mut().for_each(|part| part.h += 1);
        } else {
            above = row.len();
            parts.append(&mut row);
        }
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The box of what is painted, in the rings' picture.
    fn ink(large: &Large, cell: Size) -> [f64; 4] {
        let mut found = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for (n, pixel) in large.pixels.chunks(4).enumerate() {
            if pixel[3] > 40 {
                let x = f64::from(large.area.x * cell.w + n as i32 % large.size.w);
                let y = f64::from(large.area.y * cell.h + n as i32 / large.size.w);
                let [left, top, right, bottom] = found;
                found = [left.min(x), top.min(y), right.max(x + 1.0), bottom.max(y + 1.0)];
            }
        }
        found
    }

    #[test]
    fn the_large_figures_ink_stands_on_the_rings_centre_to_the_pixel() {
        for cell in [Size::new(12, 24), Size::new(9, 18), Size::new(11, 23), Size::new(8, 17)] {
            for (wide, rows) in [(55, 27), (54, 29), (61, 33)] {
                let (cx, cy) = (f64::from(wide * cell.w) / 2.0, f64::from(rows * cell.h) / 2.0);
                let radius = cy * 0.4;
                for line in ["9.9 GB", "196 GB", "1 023 MB", "1.1 kB", "17 B"] {
                    let large = large(line, [255; 3], (cx, cy), cell, radius);
                    let large = large.expect("there is room");
                    let [left, top, right, bottom] = ink(&large, cell);
                    let level = cy - f64::from(cell.h) / 2.0;
                    let off = ((left + right) / 2.0 - cx, (top + bottom) / 2.0 - level);
                    assert!(off.0.abs() <= 1.0 && off.1.abs() <= 1.0, "{line} {cell:?} {off:?}");
                    // within the two rows that are left out of the rings' picture for it
                    assert_eq!(large.area.h, 2, "{line} {cell:?}");
                }
            }
        }
    }

    #[test]
    fn small_rings_have_no_large_figures_and_long_names_are_cut() {
        assert!(large("196 GB", [0; 3], (100.0, 100.0), Size::new(12, 24), 40.0).is_none());
        assert_eq!(fitted("holiday", 7), "holiday");
        assert_eq!(fitted("holiday", 5), "holi…");
        assert_eq!(fitted("写真写真", 6), "写真…");
    }

    #[test]
    fn a_picture_goes_around_the_text_in_it() {
        let whole = Rect::new(0, 0, 10, 5);
        let holes = [Rect::new(3, 1, 4, 1), Rect::new(2, 2, 6, 2)];
        let parts = around(whole, &holes);
        for y in 0..5 {
            for x in 0..10 {
                let held = |r: &Rect| r.contains(x, y);
                let drawn = parts.iter().filter(|r| held(r)).count();
                assert_eq!(drawn, usize::from(!holes.iter().any(held)), "{x} {y}");
            }
        }
    }
}
