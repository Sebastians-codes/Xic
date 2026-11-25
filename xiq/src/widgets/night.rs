//! Night light: the day as an arc from sunrise to sunset at your location,
//! the sun riding it (the moon along the horizon at night), tinted by the
//! filter's temperature while it's on. The pill toggles it; the slider
//! sets the temperature (dragging it turns the filter on).

use super::*;

const HEAD_H: u32 = 22;
const SAG: f32 = 46.0; // arc height
const SLIDER_H: u32 = 20;

const DIAL_R: f32 = 44.0;

pub fn size(style: u8) -> (u32, u32) {
    match style {
        1 => (220, PAD + 2 * DIAL_R as u32 + 8 + SLIDER_H + PAD - 4),
        2 => (320, PAD + SLIDER_H + PAD),
        _ => (280, PAD + HEAD_H + 12 + SAG as u32 + 8 + 16 + 10 + SLIDER_H + PAD),
    }
}

/// Sunrise and sunset (local minutes since midnight) for day-of-year `n`
/// at `lat`/`lon` (degrees) and UTC offset `tz` hours — the NOAA sunrise
/// equation (zenith 90.833°). None during polar day / night.
pub fn sun_times(n: u32, lat: f32, lon: f32, tz: f32) -> Option<(f32, f32)> {
    let rad = std::f32::consts::PI / 180.0;
    let lng_h = lon / 15.0;
    let event = |rise: bool| -> Option<f32> {
        let t = n as f32 + ((if rise { 6.0 } else { 18.0 }) - lng_h) / 24.0;
        let m = 0.9856 * t - 3.289;
        let l = (m + 1.916 * (m * rad).sin() + 0.020 * (2.0 * m * rad).sin() + 282.634).rem_euclid(360.0);
        let mut ra = ((0.91764 * (l * rad).tan()).atan() / rad).rem_euclid(360.0);
        ra += (l / 90.0).floor() * 90.0 - (ra / 90.0).floor() * 90.0; // same quadrant as L
        let ra = ra / 15.0;
        let sin_dec = 0.39782 * (l * rad).sin();
        let cos_dec = sin_dec.asin().cos();
        let cos_h = ((90.833 * rad).cos() - sin_dec * (lat * rad).sin()) / (cos_dec * (lat * rad).cos());
        if !(-1.0..=1.0).contains(&cos_h) {
            return None;
        }
        let hh = if rise { 360.0 - cos_h.acos() / rad } else { cos_h.acos() / rad } / 15.0;
        let tt = hh + ra - 0.06571 * t - 6.622;
        Some(((tt - lng_h + tz).rem_euclid(24.0)) * 60.0)
    };
    Some((event(true)?, event(false)?))
}

fn hhmm(min: f32) -> String {
    let m = min.round() as u32 % (24 * 60);
    format!("{:02}:{:02}", m / 60, m % 60)
}

pub fn build(style: u8, body_w: u32, h: u32, ctx: &Ctx) -> (Vec<Item>, Vec<Hit>) {
    let mut b = B::new(ctx, body_w, h, 0.0);
    let (x, w) = (b.x, b.w);
    let mut y = PAD;
    let (on, temp) = ctx.night.map_or((false, 6500), |n| (n.enabled, n.temp));
    let warmth = 1.0 - (temp.saturating_sub(N::NIGHT_MIN)) as f32 / (N::NIGHT_MAX - N::NIGHT_MIN) as f32;
    let tint = if on { mix(N::fg(), N::NIGHT_TINT, 0.35 + 0.65 * warmth) } else { N::fg() };
    let fc = if on { tint } else { N::dim() };
    match style {
        1 => {
            // Dial: warmth as an arc around the temperature; click the
            // middle to toggle.
            let (cx, cy) = ((F + body_w / 2) as f32, y as f32 + DIAL_R);
            let start = -0.75 * std::f32::consts::PI;
            let sweep = 1.5 * std::f32::consts::PI;
            b.out.push(Item::Arc { cx, cy, r: DIAL_R, width: 6.0, start, sweep, color: N::track() });
            b.out.push(Item::Arc { cx, cy, r: DIAL_R, width: 6.0, start, sweep: sweep * warmth.max(0.02), color: fc });
            let t = Target::SysNight;
            let d = 2 * DIAL_R as u32 - 20;
            let inner = Rect::new((cx - DIAL_R + 10.0) as u32, (cy - DIAL_R + 10.0) as u32, d, d);
            if b.hovered(t) {
                b.circle(cx, cy, DIAL_R - 10.0, N::hover_tint());
            }
            let tc = if on { N::fg() } else { N::dim() };
            b.text(Rect::new(inner.x, (cy - 14.0) as u32, inner.w, 20), &format!("{temp}K"), tc, 14.0, Family::Mono, 0.0, HAlign::Center);
            b.text(Rect::new(inner.x, (cy + 4.0) as u32, inner.w, 16), if on { "ON" } else { "OFF" }, N::dim(), 11.0, Family::Sans, 1.5, HAlign::Center);
            b.hit(inner, t);
            y += 2 * DIAL_R as u32 + 8;
            slider(&mut b, Rect::new(x, y, w, SLIDER_H), 1.0 - warmth, fc, Target::SysNightSlider);
            return b.done();
        }
        2 => {
            // Compact: NIGHT (toggle) ▬▬▬●▬▬ 4500K.
            b.label(x, y, SLIDER_H, "night");
            toggle(&mut b, x + 54, y, SLIDER_H, on, Target::SysNight);
            let sx = x + 54 + 22 + 10;
            slider(&mut b, Rect::new(sx, y, w - (sx - x) - 56, SLIDER_H), 1.0 - warmth, fc, Target::SysNightSlider);
            let vc = if on { N::fg() } else { N::dim() };
            b.text(Rect::new(x + w - 52, y, 52, SLIDER_H), &format!("{temp}K"), vc, 12.0, Family::Mono, 0.0, HAlign::Right);
            return b.done();
        }
        _ => {}
    }

    b.label(x, y, HEAD_H, "night light");
    // Toggle pill + temperature.
    let t = Target::SysNight;
    let pill = Rect::new(x + w - 22, y + (HEAD_H - 6) / 2, 22, 6);
    let pc = if on { tint } else if b.hovered(t) { with_alpha(N::accent(), 0.3) } else { N::track() };
    b.rect(pill, pc, 3.0);
    b.hit(Rect::new(x + w - 30, y, 30, HEAD_H), t);
    let tc = if on { N::fg() } else { N::dim() };
    b.text(Rect::new(x + w - 30 - 70, y, 64, HEAD_H), &format!("{temp}K"), tc, 12.0, Family::Mono, 0.0, HAlign::Right);
    y += HEAD_H + 12;

    // The arc: a circular segment spanning the width, SAG tall.
    let chord = w as f32 - 16.0;
    let r = (chord * chord / 4.0 + SAG * SAG) / (2.0 * SAG);
    let half = (chord / 2.0 / r).asin();
    let base = y as f32 + SAG;
    let (cx, cy) = (x as f32 + w as f32 / 2.0, base + (r - SAG));
    let c = ctx.clock;
    let times = sun_times(c.day_of_year, N::NIGHT_LAT.parse().unwrap_or(0.0), N::NIGHT_LON.parse().unwrap_or(0.0), c.utc_offset);
    let (rise, set) = times.unwrap_or((6.0 * 60.0, 18.0 * 60.0));
    let day = (c.minutes - rise) / (set - rise);
    let dim = with_alpha(N::accent(), 0.18);
    b.out.push(Item::Arc { cx, cy, r, width: 2.0, start: -half, sweep: 2.0 * half, color: dim });
    // Horizon.
    b.rect(Rect::new(x, base.round() as u32, w, 1), N::track(), 0.0);
    if (0.0..=1.0).contains(&day) {
        // Daytime: the travelled part bright, the sun with a halo.
        b.out.push(Item::Arc { cx, cy, r, width: 2.0, start: -half, sweep: 2.0 * half * day, color: with_alpha(tint, 0.7) });
        let a = -half + 2.0 * half * day;
        let (sx, sy) = (cx + r * a.sin(), cy - r * a.cos());
        b.out.push(Item::Arc { cx: sx, cy: sy, r: 10.0, width: 3.0, start: 0.0, sweep: std::f32::consts::TAU, color: with_alpha(tint, 0.25) });
        b.circle(sx, sy, 6.5, tint);
    } else {
        // Night: the moon walks along the horizon from sunset to sunrise.
        let night_len = 24.0 * 60.0 - (set - rise);
        let since = (c.minutes - set).rem_euclid(24.0 * 60.0);
        let f = (since / night_len).clamp(0.0, 1.0);
        let mx = x as f32 + 8.0 + f * chord;
        let my = base - 12.0;
        b.circle(mx, my, 7.0, tint);
        b.circle(mx + 3.5, my - 2.5, 6.0, N::bg()); // the bite
    }
    y = base as u32 + 8;
    b.text(Rect::new(x, y, 80, 16), &format!("\u{2191} {}", hhmm(rise)), N::dim(), 11.0, Family::Mono, 0.0, HAlign::Left);
    b.text(Rect::new(x + w - 80, y, 80, 16), &format!("{} \u{2193}", hhmm(set)), N::dim(), 11.0, Family::Mono, 0.0, HAlign::Right);
    y += 16 + 10;

    // Temperature: warm (left) ... neutral (right), knob tinted.
    let track = Rect::new(x + 6, y + (SLIDER_H - 6) / 2, w - 12, 6);
    let frac = (temp.saturating_sub(N::NIGHT_MIN)) as f32 / (N::NIGHT_MAX - N::NIGHT_MIN) as f32;
    b.rect(track, N::track(), 3.0);
    let fill = (track.w as f32 * frac).round() as u32;
    let fc = if on { tint } else { N::dim() };
    if fill > 0 {
        b.rect(Rect::new(track.x, track.y, fill, track.h), fc, 3.0);
    }
    let t = Target::SysNightSlider;
    let knob = if b.hovered(t) { 7.0 } else { 6.0 };
    b.circle((track.x + fill) as f32, (track.y + 3) as f32, knob, fc);
    b.hits.push(Hit { area: Rect::new(x, y, w, SLIDER_H), track, target: t });
    b.done()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sun_times_are_plausible() {
        // Gothenburg-ish (57.7 N, 12.9 E), late November, CET: ~08:15 / 15:35.
        let (rise, set) = sun_times(328, 57.72, 12.94, 1.0).unwrap();
        assert!((7.5 * 60.0..9.0 * 60.0).contains(&rise), "rise {}", hhmm(rise));
        assert!((15.0 * 60.0..16.5 * 60.0).contains(&set), "set {}", hhmm(set));
        // Midsummer: long day.
        let (r2, s2) = sun_times(172, 57.72, 12.94, 2.0).unwrap();
        assert!(s2 - r2 > 17.0 * 60.0);
        // Polar night.
        assert!(sun_times(355, 78.0, 15.0, 1.0).is_none());
    }
}
