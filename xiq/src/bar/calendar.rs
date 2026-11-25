//! The calendar droplet (Notch.qml `calPanel` + CalContent.qml), as pure
//! geometry, month maths and display list. `app` owns the surface.
//!
//! It hangs under the bar just right of the clock bump and unrolls exactly
//! like the now-playing panel (same `Droplet` shape and 320 ms roll). Content:
//! a header with ‹ › month navigation and "NOVEMBER 2026", a MO..SU row, and
//! a 7×6 day grid (Monday first) with today as a filled circle and a faint
//! circle under the hovered day.

use crate::app::Hit;
use crate::model::Target;
use crate::bar::nowplaying::{Geom, F};
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::config as N;
use crate::ui::scene::{Align, HAlign, Item, Style};

/// CalContent.qml metrics.
const BODY_W: u32 = 284;
const PAD_V: u32 = 14;
const PAD_X: u32 = 16;
const GAP: u32 = 8;
const HEADER_H: u32 = 20;
const WEEK_H: u32 = 16;
const CELL_W: u32 = 36;
const CELL_H: u32 = 28;
const DOT: u32 = 26;
const TEXT_SIZE: f32 = 13.0;
const ARROW_SIZE: f32 = 16.0;


const MONTHS: [&str; 12] = [
    "JANUARY", "FEBRUARY", "MARCH", "APRIL", "MAY", "JUNE", "JULY", "AUGUST", "SEPTEMBER", "OCTOBER", "NOVEMBER",
    "DECEMBER",
];
const WEEKDAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

/// A calendar date: (year, month 1..=12, day 1..=31).
pub type Date = (i32, u32, u32);

/// Today in local time.
pub fn today() -> Date {
    unsafe {
        let t: libc::time_t = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        (tm.tm_year + 1900, tm.tm_mon as u32 + 1, tm.tm_mday as u32)
    }
}

pub fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        2 if is_leap(y) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Day of week, Monday = 0 (Sakamoto's method).
pub fn weekday_mon0(y: i32, m: u32, d: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[m as usize - 1] + d as i32).rem_euclid(7);
    ((sun0 + 6) % 7) as u32
}

/// The month shown: `today`'s month moved by `offset` months.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Month {
    pub year: i32,
    pub month: u32,
    pub days: u32,
    /// Grid column of the 1st (Monday = 0).
    pub first: u32,
    /// Day number to highlight as today, if this is the current month.
    pub today: Option<u32>,
}

impl Month {
    pub fn new(today: Date, offset: i32) -> Self {
        let idx = today.0 * 12 + today.1 as i32 - 1 + offset;
        let (year, month) = (idx.div_euclid(12), idx.rem_euclid(12) as u32 + 1);
        Self {
            year,
            month,
            days: days_in_month(year, month),
            first: weekday_mon0(year, month, 1),
            today: (offset == 0).then_some(today.2),
        }
    }

    /// Day number in grid cell `i` (0..42), if it belongs to this month.
    pub fn day_at(&self, i: u32) -> Option<u32> {
        let d = i as i64 - self.first as i64 + 1;
        (d >= 1 && d <= self.days as i64).then_some(d as u32)
    }

    pub fn label(&self) -> String {
        format!("{} {}", MONTHS[self.month as usize - 1], self.year)
    }
}

/// Panel placement: body starts `2 * filletR` right of the bump, as in
/// Notch.qml (`left: screen/2 + bumpW/2 + 2*filletR`, `bodyW: 284`).
pub fn geom(screen_w: u32, bump_w: u32) -> Option<Geom> {
    geom_at(screen_w, screen_w as i32 / 2 + bump_w as i32 / 2 + 2 * N::FILLET as i32)
}

/// Its body's width.
pub const WIDTH: u32 = BODY_W;

/// The calendar with its body's left edge at screen x `left`.
pub fn geom_at(screen_w: u32, left: i32) -> Option<Geom> {
    if left < F as i32 || left as u32 + BODY_W + F > screen_w {
        return None;
    }
    let h = PAD_V + HEADER_H + GAP + WEEK_H + GAP + 6 * CELL_H + PAD_V;
    Some(Geom { margin_left: left - F as i32, w: BODY_W + 2 * F, h, body_w: BODY_W })
}

/// Content origin (x of column 0) and the rows' y positions.
struct Layout {
    cx: u32,
    header_y: u32,
    week_y: u32,
    grid_y: u32,
}

fn layout() -> Layout {
    let cx = F + PAD_X + (BODY_W - 2 * PAD_X - 7 * CELL_W) / 2;
    let header_y = PAD_V;
    let week_y = header_y + HEADER_H + GAP;
    let grid_y = week_y + WEEK_H + GAP;
    Layout { cx, header_y, week_y, grid_y }
}

fn cell(l: &Layout, i: u32) -> Rect {
    Rect::new(l.cx + (i % 7) * CELL_W, l.grid_y + (i / 7) * CELL_H, CELL_W, CELL_H)
}

/// The ‹ and › glyph boxes at the header's ends.
fn arrows(l: &Layout, fonts: &FontSet) -> (Rect, Rect) {
    let aw = fonts.measure(Family::Sans, "\u{203a}", ARROW_SIZE, 0.0).max(6);
    let prev = Rect::new(l.cx, l.header_y, aw, HEADER_H);
    let next = Rect::new(l.cx + 7 * CELL_W - aw, l.header_y, aw, HEADER_H);
    (prev, next)
}

/// Pointer targets: generous arrow areas, and each in-month day cell.
pub fn hits(month: &Month, fonts: &FontSet) -> Vec<Hit> {
    let l = layout();
    let (prev, next) = arrows(&l, fonts);
    let grow = |r: Rect| Rect::new(r.x.saturating_sub(8), r.y.saturating_sub(4), r.w + 16, r.h + 8);
    let mut v = vec![
        Hit { area: grow(prev), track: prev, target: Target::CalPrev },
        Hit { area: grow(next), track: next, target: Target::CalNext },
    ];
    for i in 0..42 {
        if month.day_at(i).is_some() {
            let c = cell(&l, i);
            v.push(Hit { area: c, track: c, target: Target::CalDay(i as u8) });
        }
    }
    v
}

fn text(rect: Rect, s: String, color: [u8; 4], size: f32, family: Family, tracking: f32, halign: HAlign) -> Item {
    Item::Text { rect, text: s, color, size, family, tracking, halign, valign: Align::Center, clip: false, tag: None }
}

/// The calendar's display list at unroll `ext_h` px.
pub fn items(g: &Geom, month: &Month, ext_h: u32, hover: Option<Target>, fonts: &FontSet) -> Vec<Item> {
    let mut out = Vec::new();
    if ext_h == 0 {
        return out;
    }
    let l = layout();
    out.push(Item::Droplet {
        x: F as f32,
        y: 0.0,
        w: g.body_w as f32,
        ext: ext_h as f32,
        fillet: F as f32,
        radius: 18.0,
        color: N::bar_bg(),
    });

    // Header: ‹ MONTH YEAR ›
    let (prev, next) = arrows(&l, fonts);
    let arrow_c = |t| if hover == Some(t) { N::accent() } else { N::dim() };
    out.push(text(prev, "\u{2039}".into(), arrow_c(Target::CalPrev), ARROW_SIZE, Family::Sans, 0.0, HAlign::Left));
    out.push(text(next, "\u{203a}".into(), arrow_c(Target::CalNext), ARROW_SIZE, Family::Sans, 0.0, HAlign::Right));
    let header = Rect::new(l.cx, l.header_y, 7 * CELL_W, HEADER_H);
    out.push(text(header, month.label(), N::fg(), TEXT_SIZE, Family::Sans, 1.5, HAlign::Center));

    // Weekday row.
    for (i, wd) in WEEKDAYS.iter().enumerate() {
        let r = Rect::new(l.cx + i as u32 * CELL_W, l.week_y, CELL_W, WEEK_H);
        out.push(text(r, wd.to_string(), N::dim(), TEXT_SIZE, Family::Sans, 1.0, HAlign::Center));
    }

    // Day grid.
    for i in 0..42u32 {
        let Some(day) = month.day_at(i) else { continue };
        let c = cell(&l, i);
        let dot = Rect::new(c.x + (CELL_W - DOT) / 2, c.y + (CELL_H - DOT) / 2, DOT, DOT);
        let is_today = month.today == Some(day);
        if is_today {
            out.push(Item::Panel { rect: dot, style: Style::default().bg(N::accent()).radius(DOT as f32 / 2.0), tag: None });
        } else if hover == Some(Target::CalDay(i as u8)) {
            out.push(Item::Panel { rect: dot, style: Style::default().bg(N::DAY_HOVER).radius(DOT as f32 / 2.0), tag: None });
        }
        let color = if is_today { N::on_accent() } else { N::fg() };
        out.push(text(c, day.to_string(), color, TEXT_SIZE, Family::Mono, 0.0, HAlign::Center));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weekdays_are_right() {
        assert_eq!(weekday_mon0(2026, 11, 24), 1, "2026-11-24 is a Tuesday");
        assert_eq!(weekday_mon0(2024, 2, 29), 3, "2024-02-29 was a Thursday");
        assert_eq!(weekday_mon0(2000, 1, 1), 5, "2000-01-01 was a Saturday");
    }

    #[test]
    fn month_lengths_and_leap_years() {
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(2100, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(2026, 11), 30);
    }

    #[test]
    fn month_navigation_wraps_years() {
        let t = (2026, 11, 24);
        let m = Month::new(t, 0);
        assert_eq!((m.year, m.month, m.today), (2026, 11, Some(24)));
        assert_eq!(m.first, 6, "Nov 1 2026 is a Sunday -> last column");
        assert_eq!(m.label(), "NOVEMBER 2026");
        let n = Month::new(t, 2);
        assert_eq!((n.year, n.month, n.today), (2027, 1, None), "no 'today' in other months");
        let p = Month::new(t, -11);
        assert_eq!((p.year, p.month), (2025, 12));
    }

    #[test]
    fn grid_cells_map_to_days() {
        let m = Month::new((2026, 11, 24), 0);
        assert_eq!(m.day_at(5), None, "before the 1st");
        assert_eq!(m.day_at(6), Some(1));
        assert_eq!(m.day_at(6 + 29), Some(30));
        assert_eq!(m.day_at(6 + 30), None, "after the 30th");
    }

    #[test]
    fn geom_sits_right_of_the_bump() {
        // 1920 wide, bump 103: left = 960 + 51 + 24 = 1035.
        let g = geom(1920, 103).unwrap();
        assert_eq!(g.margin_left, 1035 - F as i32);
        assert_eq!(g.body_w, 284);
        assert_eq!(g.h, 14 + 20 + 8 + 16 + 8 + 168 + 14);
        assert!(geom(700, 103).is_none(), "doesn't fit -> no calendar");
    }
}
