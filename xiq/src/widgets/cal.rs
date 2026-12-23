//! Calendar "Date" design: today, big — the day number, its weekday, the
//! month and year. ("Month" is the bar's calendar panel itself.)

use super::*;

const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Sized to the widest of its lines (the longest weekday / month), so the
/// margins are even all round.
pub fn size(ctx: &Ctx) -> (u32, u32) {
    let f = ctx.fonts;
    let day = f.measure(Family::Mono, "30", 54.0, 0.0);
    let wd = f.measure(Family::Sans, "Wednesday", 14.0, 0.0);
    let my = f.measure(Family::Sans, "SEPTEMBER 2026", 11.0, 1.5);
    (day.max(wd).max(my) + 2 * PAD, PAD + 81 + PAD)
}

pub fn build(body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    let mut b = B::new(ctx, body_w, h, F as f32);
    let (x, w) = (b.x, b.w);
    let c = ctx.clock;
    let y = PAD;
    // (Lifted: big numerals sit low in their line box.)
    b.text(Rect::new(x, y - 16, w, 48), &c.day.to_string(), N::fg(), 54.0, Family::Mono, 0.0, HAlign::Left);
    let wd = WEEKDAYS[c.weekday as usize % 7];
    b.text(Rect::new(x, y + 45, w, 20), wd, N::quiet_ink(N::accent()), 14.0, Family::Sans, 0.0, HAlign::Left);
    let my = format!("{} {}", MONTHS[(c.month.max(1) - 1) as usize % 12], c.year);
    b.text(Rect::new(x, y + 65, w, 18), &my.to_uppercase(), N::dim(), 11.0, Family::Sans, 1.5, HAlign::Left);
    b.done()
}
