//! The bar's clock, detached. Designs:
//! - Digital: the time big, the date beneath.
//! - Minimal: just the time.
//! - Analog: a face with hour ticks and hands.

use super::*;

pub const STYLES: [&str; 3] = ["Digital", "Minimal", "Analog"];
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const FACE_R: f32 = 56.0;

/// Width of the widest time ("00:00": the font is monospaced).
fn time_w(ctx: &Ctx, size: f32) -> u32 {
    ctx.fonts.measure(Family::Mono, "00:00", size, 0.0)
}

fn date_line(c: &Clock) -> String {
    format!("{} {} {}", WEEKDAYS[c.weekday as usize % 7], c.day, MONTHS[(c.month.max(1) - 1) as usize % 12])
}

/// Sized to the content, so the margins are the same all round. (The
/// vertical numbers were measured from rendered ink: big numerals sit low
/// in their line box.)
pub fn size(style: u8, ctx: &Ctx) -> (u32, u32) {
    match style {
        1 => (time_w(ctx, 38.0) + 2 * PAD - 4, PAD + 29 + PAD),
        2 => (2 * (FACE_R as u32 + PAD), 2 * (FACE_R as u32 + PAD)),
        _ => {
            // Today's date line, so the card hugs it (it changes daily).
            let date_w = ctx.fonts.measure(Family::Sans, &date_line(&ctx.clock), 13.0, 0.0);
            ((time_w(ctx, 44.0) - 5).max(date_w) + 2 * PAD, PAD + 60 + PAD)
        }
    }
}

fn hhmm(c: &Clock) -> String {
    let m = c.minutes as u32;
    format!("{:02}:{:02}", m / 60 % 24, m % 60)
}

pub fn build(style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    // Detaches from the clock bump: start from a droplet hanging there.
    let mut b = B::new(ctx, body_w, h, F as f32);
    let (x, w) = (b.x, b.w);
    let c = ctx.clock;
    match style {
        // Big numerals sit low in their line box (the font's ascent room):
        // lift them so the card's margins look even.
        // (The card hugs the ink; the text box is the full advance width,
        // reaching into the margins, so nothing gets elided.)
        1 => b.text(Rect::new(x - 4, PAD - 13, w + 8, 44), &hhmm(&c), N::fg(), 38.0, Family::Mono, 0.0, HAlign::Center),
        2 => {
            let (cx, cy) = ((F + body_w / 2) as f32, (h / 2) as f32);
            b.circle(cx, cy, FACE_R, with_alpha(N::fg(), 0.04));
            // Hour ticks.
            let ticks: Vec<f32> = (0..12).map(|i| if i % 3 == 0 { 7.0 } else { 3.0 }).collect();
            b.out.push(Item::Rays { cx, cy, r0: FACE_R - 10.0, width: 2.0, lens: Arc::new(ticks), color: with_alpha(N::fg(), 0.55) });
            let hand = |frac: f32, len: f32| {
                let a = std::f32::consts::TAU * frac;
                (cx + len * a.sin(), cy - len * a.cos())
            };
            let mins = c.minutes;
            let (hx, hy) = hand((mins / 60.0 % 12.0) / 12.0, FACE_R * 0.5);
            let (mx, my) = hand((mins % 60.0) / 60.0, FACE_R * 0.75);
            // Hands in the text colour; just the minute hand takes the accent.
            b.out.push(Item::Line { x0: cx, y0: cy, x1: hx, y1: hy, width: 4.0, color: N::fg() });
            b.out.push(Item::Line { x0: cx, y0: cy, x1: mx, y1: my, width: 2.5, color: N::accent() });
            // The second hand: thin, a short tail past the centre, ticking
            // (springing to each second, see `WData`).
            let sec = ctx.live.sec.unwrap_or((mins.fract() * 60.0).floor());
            let (sx, sy) = hand(sec / 60.0, FACE_R * 0.82);
            let (tx, ty) = hand(sec / 60.0 + 0.5, FACE_R * 0.16);
            b.out.push(Item::Line { x0: tx, y0: ty, x1: sx, y1: sy, width: 1.2, color: with_alpha(N::accent(), 0.85) });
            b.circle(cx, cy, 3.5, N::fg());
            b.circle(cx, cy, 1.6, N::accent());
        }
        _ => {
            b.text(Rect::new(x - 2, PAD - 15, w + 8, 52), &hhmm(&c), N::fg(), 44.0, Family::Mono, 0.0, HAlign::Left);
            b.text(Rect::new(x, PAD + 43, w, 18), &date_line(&c), N::dim(), 13.0, Family::Sans, 0.0, HAlign::Left);
        }
    }
    b.done()
}
