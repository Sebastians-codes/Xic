//! The timeline: the clip's parts on a strip, and under it on the same time
//! what is written, where the picture is closer, music and what is heard. All
//! of it is there at once, and pulled about where it is. Pure.

use super::view::{clock, fine_clock, title, Page, Shape};
use super::*;
use crate::services::xlip::join::Way;
use crate::services::xlip::sound;
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

/// What is before the strip and the lanes: what they are of, and a way to put
/// something on them.
pub const HEAD: u32 = 208;
/// What a part is held by, on its top.
const HANDLE: u32 = 16;
const WHITE: N::Rgba = [255, 255, 255, 240];
/// What is not in the copy.
const OUT: N::Rgba = [0, 0, 0, 175];

pub fn draw(page: &mut Page, p: &Panel, of: &Source, shape: &Shape) {
    let edit = p.edit(of);
    // (Of sound alone only what is heard.)
    let stack = match of.is_sound() {
        true => shape.stack([0, 0, Sort::Songs.rows(&edit)], of.tracks.len()),
        false => shape.stack(Sort::ALL.map(|s| s.rows(&edit)), of.tracks.len()),
    };
    ruler(page, of, shape);
    strip(page, p, of, shape);
    let head = |r: Rect| Rect::new(r.x - HEAD, r.y, HEAD - 12, r.h);
    let at = head(shape.strip);
    let (what, add) = if of.is_sound() { ("Recording", "Add sound") } else { ("Video", "Add clip") };
    page.text(Rect { h: 20, y: at.y + at.h / 2 - 24, ..at }, what, N::fg(), 13.0, HAlign::Left);
    page.button(Rect::new(at.x, at.y + at.h / 2, 84, 24), add, Act::AddClips, false);
    if edit.parts().len() > 1 {
        page.text(Rect::new(at.x + 92, at.y + at.h / 2, at.w - 92, 24), "drag to reorder", N::dim(), 11.5, HAlign::Left);
    }
    for (sort, r) in Sort::ALL.into_iter().zip(stack.blocks).filter(|s| s.1.h > 0) {
        blocks::draw(page, p, of, shape, (sort, r));
        blocks::head(page, sort, head(r));
    }
    mixer::lanes(page, p, of, shape, (stack.tracks, stack.step));
    // Down over all of it.
    let bottom = stack.tracks + stack.step * of.tracks.len().clamp(1, sound::MOST) as u32;
    let there = |at: f64| shape.span(of).holds(at).then(|| shape.part(of, at, at).x);
    if let Some(x) = there(p.place()) {
        page.panel(Rect::new(x.max(1) - 1, shape.ruler.y + 4, 2, bottom - shape.ruler.y - 4), WHITE, 1.0);
        // It can be taken hold of, among the times.
        page.items.push(Item::Pill { x: x as f32 - 5.0, y: shape.ruler.y as f32 + 2.0, w: 10.0, h: 10.0, color: N::mark() });
    }
    if let Some((at, x)) = p.skim.at().and_then(|at| Some((at, there(at)?))).filter(|_| p.hold.is_none()) {
        skimmed(page, at, x, shape, bottom);
    }
    if let Some(x) = p.snap.and_then(there) {
        // What the pointer keeps to.
        page.panel(Rect::new(x.max(1) - 1, shape.ruler.y, 2, bottom - shape.ruler.y), N::mark(), 0.0);
    }
}

/// Seconds between two of the ruler's times, at least `least` px apart.
fn apart(length: f64, w: u32, least: f64) -> f64 {
    const STEPS: [f64; 13] = [0.02, 0.05, 0.1, 0.2, 0.5, 1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0];
    STEPS.into_iter().find(|s| s / length * w as f64 >= least).unwrap_or(300.0)
}

/// What a time on the ruler is called, where they are `step` apart.
fn named(t: f64, step: f64) -> String {
    match step {
        s if s >= 1.0 => format!("{}:{:02}", t.round() as u64 / 60, t.round() as u64 % 60),
        s if s >= 0.1 => clock(t),
        _ => fine_clock(t),
    }
}

/// The times above the strip; a press there goes to one and picks nothing.
fn ruler(page: &mut Page, of: &Source, shape: &Shape) {
    let r = shape.ruler;
    let span = shape.span(of);
    let step = apart(span.length(), r.w, 76.0);
    let fine = step / 5.0;
    let first = (span.0 / fine).ceil() as u64;
    for n in first.. {
        let t = n as f64 * fine;
        if t > span.1 + 1e-9 {
            break;
        }
        let x = r.x + (span.along(t) * r.w as f64).round() as u32;
        let whole = n % 5 == 0;
        let h = if whole { 7 } else { 4 };
        page.panel(Rect::new(x, r.bottom() - h, 1, h), N::dot(), 0.0);
        if whole && x + 8 < r.right() {
            let at = named(t, step);
            page.cut_off(Rect::new(x + 4, r.y, 60.min(r.right() - x - 4), 13), &at, HAlign::Left);
        }
    }
    // The time before that, as it goes out of sight.
    if let Some(t) = Some((span.0 / step).floor() * step).filter(|t| *t < span.0 - 1e-9) {
        let out = ((span.0 - t) / span.length() * r.w as f64).round() as u32;
        let at = named(t, step);
        let wide = (4 + page.fonts.measure(Family::Sans, &at, 10.0, 0.0)).saturating_sub(out);
        page.cut_off(Rect::new(r.x, r.y, wide, 13), &at, HAlign::Right);
    }
    // Down to the strip, so that there is no gap to miss it in.
    page.hit(Rect::new(r.x, r.y, r.w, shape.strip.y - r.y), r, Act::Ruler);
}

/// The clip from start to end, with what is left out darkened.
pub fn strip(page: &mut Page, p: &Panel, of: &Source, shape: &Shape) {
    let r = shape.strip;
    let span = shape.span(of);
    page.panel(r, N::hover_tint(), 8.0);
    let seen = if of.is_sound() { Vec::new() } else { p.seen_of(span, r.w) };
    if of.is_sound() {
        wave::strip(page, p, of, shape);
    }
    for s in &seen {
        if let Some(film) = p.reels.film(s, r.h) {
            let radius = if seen.len() == 1 { 8.0 } else { 0.0 };
            page.items.push(Item::Film { rect: Rect::new(r.x + s.x, r.y, s.w, r.h), radius, film });
        }
    }
    let edit = p.edit(of);
    let part = |a: f64, b: f64| shape.part(of, a, b);
    let x = |t: f64| part(t, t).x;
    page.panel(part(0.0, edit.start), OUT, 0.0);
    page.panel(part(edit.end, of.length), OUT, 0.0);
    for pace in &edit.paces {
        let at = Rect::intersect(part(pace.from, pace.to), part(edit.start, edit.end));
        page.panel(Rect::new(at.x, r.bottom() - 4, at.w, 4), N::mark(), 0.0);
        if at.w > 44 && r.h > 50 {
            let tag = Rect::new(at.x + 6, r.bottom() - 23, 38, 16);
            page.panel(tag, [0, 0, 0, 170], 8.0);
            page.text(tag, &format!("{}\u{d7}", pace.speed), WHITE, 11.0, HAlign::Center);
        }
    }
    for (a, b) in edit.cuts.iter().filter(|c| !c.is_split()).map(|c| (c.from, c.to)) {
        page.panel(Rect::intersect(part(a, b), part(edit.start, edit.end)), OUT, 0.0);
    }
    for (a, b) in p.spans() {
        let (at, color) = (part(a.min(b), a.max(b)), N::accent());
        page.panel(at, [color[0], color[1], color[2], 70], 0.0);
        for side in [Rect { h: 2, ..at }, Rect { y: at.bottom() - 2, h: 2, ..at }, Rect { w: 2.min(at.w), ..at }, Rect { x: at.right().saturating_sub(2), w: 2.min(at.w), ..at }] {
            page.panel(side, color, 0.0);
        }
    }
    let held = matches!(p.hold, Some((Hold::Carry { .. }, _)));
    if !p.large {
        let ends = [(edit.start, Act::Start), (edit.end, Act::End)].into_iter().filter(|e| span.holds(e.0));
        corners(page, &edit, of, shape);
        for (k, overlap) in edit.overlaps().into_iter().enumerate().take(255) {
            meets(page, p, (&edit, k as u8, overlap), of, shape);
        }
        for (at, act) in ends {
            page.hit(Rect::new(x(at).saturating_sub(7), r.y - 3, 14, r.h + 6), r, act);
        }
        handles(page, p, &edit, of, shape);
    }
    for at in [edit.start, edit.end].into_iter().filter(|at| span.holds(*at)) {
        page.panel(Rect::new(x(at) - 3, r.y - 3, 6, r.h + 6), N::accent(), 3.0);
    }
    if held {
        carried(page, p, of, shape);
    }
    let now = p.place();
    if p.large && span.holds(now) {
        page.panel(Rect::new(x(now) - 1, r.y - 2, 2, r.h + 4), WHITE, 1.0);
    }
    page.hit(r, r, Act::Strip);
    roll(page, of, shape, now);
}

/// Each of several parts by its name and how long it is, which is what it is
/// held by.
fn handles(page: &mut Page, p: &Panel, edit: &Edit, of: &Source, shape: &Shape) {
    let parts = edit.parts();
    if parts.len() < 2 {
        return;
    }
    let one = edit.shots.windows(2).all(|s| s[0].path == s[1].path);
    for (k, &(a, b)) in parts.iter().enumerate().take(255) {
        let at = shape.part(of, a, b);
        if at.w < 12 {
            continue;
        }
        let act = Act::Piece(k as u8);
        let r = Rect::new(at.x + 3, at.y + 2, at.w - 6, HANDLE);
        let picked = p.marks((a, b));
        let fill = if picked { N::accent() } else if page.over(act) { [70, 70, 70, 235] } else { [0, 0, 0, 170] };
        page.panel(r, fill, 5.0);
        let ink = if picked { N::on_accent() } else { [255, 255, 255, 225] };
        let mut left = r.x + 5;
        if r.w >= 44 {
            page.items.push(Item::Icon { rect: Rect::new(left, r.y + 3, 10, 10), icon: Icon::Grip, color: ink });
            left += 14;
        }
        let long = format!("{:.1} s", b - a);
        let shot = edit.shot((a + b) / 2.0).filter(|_| !one).map(|s| title(&s.0.path).0);
        let wide = page.fonts.measure(Family::Sans, &long, 10.5, 0.0) + 2;
        let room = (r.right() - 5).saturating_sub(left);
        if let Some(name) = shot.filter(|_| room >= wide + 40) {
            page.text(Rect::new(left, r.y, room - wide - 8, r.h), &name, ink, 10.5, HAlign::Left);
        }
        if room >= wide {
            page.text(Rect::new(r.right() - 5 - wide, r.y, wide, r.h), &long, ink, 10.5, HAlign::Right);
        }
        page.hit(r, shape.strip, act);
    }
}

/// How the clip comes out of black and goes into it, by its corners.
fn corners(page: &mut Page, edit: &Edit, of: &Source, shape: &Shape) {
    let (r, span) = (shape.strip, shape.span(of));
    let top = r.y + HANDLE + 5;
    for (start, edge, tenths) in [(true, edit.start, edit.opens), (false, edit.end, edit.closes)] {
        let long = tenths as f64 / 10.0 * edit.speed_at(if start { edge } else { edge - 1e-3 });
        let inner = if start { (edge + long).min(edit.end) } else { (edge - long).max(edit.start) };
        if !span.holds(inner) {
            continue;
        }
        let (from, to) = (shape.part(of, edge, edge).x, shape.part(of, inner, inner).x);
        if tenths > 0 && from != to {
            page.panel(Rect::new(from.min(to), r.y, from.abs_diff(to), r.h), [0, 0, 0, 110], 0.0);
            slope(page, (from, r.bottom() - 2), (to, r.y + 2));
        }
        // Clear of the edge that is pulled.
        let x = if start { to.max(from + 14) } else { to.min(from.saturating_sub(14)) };
        let act = Act::Opening(start);
        let d = if page.over(act) { 12 } else { 8 };
        page.panel(Rect::new(x - d / 2, top + 4 - d / 2, d, d), if tenths > 0 { N::mark() } else { WHITE }, d as f32 / 2.0);
        page.hit(Rect::new(x - 7, top - 4, 14, 16), r, act);
    }
}

fn slope(page: &mut Page, (x0, y0): (u32, u32), (x1, y1): (u32, u32)) {
    page.items.push(Item::Line { x0: x0 as f32, y0: y0 as f32, x1: x1 as f32, y1: y1 as f32, width: 1.5, color: [255, 255, 255, 200] });
}

/// Where two parts meet: the edges of what is missing between them, how far
/// they are seen together, and the knob that is pulled for that.
fn meets(page: &mut Page, p: &Panel, (edit, k, (before, after)): (&Edit, u8, (f64, f64)), of: &Source, shape: &Shape) {
    let (cut, r, span) = (edit.cuts[k as usize], shape.strip, shape.span(of));
    if cut.to < edit.start || cut.from > edit.end || !(span.holds(cut.from) || span.holds(cut.to) || (cut.from < span.0 && cut.to > span.1)) {
        return;
    }
    let x = |t: f64| shape.part(of, t, t).x;
    let (from, to) = (x(cut.from.max(edit.start)), x(cut.to.min(edit.end)));
    let picked = p.cut() == Some(k as usize);
    let (first, last) = (x(cut.from - before), x(cut.to + after));
    let set = cut.way != Way::Cut;
    let mut tint = N::mark();
    tint[3] = 95;
    page.panel(Rect::new(first, r.y, from - first, r.h), tint, 0.0);
    page.panel(Rect::new(to, r.y, last - to, r.h), tint, 0.0);
    if from > first + 4 {
        slope(page, (first, r.y + 2), (from, r.bottom() - 2));
    }
    if last > to + 4 {
        slope(page, (to, r.bottom() - 2), (last, r.y + 2));
    }

    // The knob, by the name of how they meet where there is room.
    let middle = (from + to) / 2;
    let y = r.y + (r.h + HANDLE) / 2;
    let act = Act::Meet(k);
    let over = page.over(act) || [true, false].into_iter().any(|b| page.over(Act::MeetEnd(k, b)));
    let name = join::WAYS.iter().find(|w| w.0 == cut.way).map_or("", |w| w.1);
    let said = format!("{name} {} s", cut.takes as f64 / 10.0);
    let wide = page.fonts.measure(Family::Sans, &said, 11.0, 0.0) + 16;
    let d = if set && last - first >= wide + 12 { (wide, 18) } else if over || picked { (18, 18) } else { (14, 14) };
    let knob = Rect::new(middle.saturating_sub(d.0 / 2).max(r.x), y - d.1 / 2, d.0, d.1);

    for (start, at, x) in [(true, cut.from - before, first), (false, cut.to + after, last)] {
        if set && span.holds(at) {
            let act = Act::MeetEnd(k, start);
            let w = if page.over(act) { 6 } else { 4 };
            page.panel(Rect::new(x.saturating_sub(w / 2), y - 8, w, 16), WHITE, 2.0);
        }
    }
    let line = if picked { N::accent() } else { [255, 255, 255, 150] };
    if cut.is_split() {
        page.panel(Rect::new(from.max(1) - 1, r.y, 3, r.h), if picked || page.over(Act::Seam(k)) { N::accent() } else { [0, 0, 0, 210] }, 0.0);
    } else {
        let all = Rect::new(from, r.y, to - from, r.h);
        if picked {
            let [red, green, blue, _] = N::accent();
            page.panel(all, [red, green, blue, 50], 0.0);
            page.panel(Rect { h: 2, ..all }, N::accent(), 0.0);
            page.panel(Rect { y: r.bottom() - 2, h: 2, ..all }, N::accent(), 0.0);
        } else if page.over(Act::PickCut(k)) {
            page.panel(all, [255, 255, 255, 30], 0.0);
        }
        for (start, at, x) in [(true, cut.from, from), (false, cut.to, to)] {
            if span.holds(at) {
                let act = Act::CutEdge(k, start);
                page.panel(Rect::new(x.max(1) - 1, r.y, if page.over(act) { 4 } else { 2 }, r.h), if page.over(act) { N::accent() } else { line }, 0.0);
            }
        }
    }
    let ring = |by: u32| Rect::new(knob.x.saturating_sub(by), knob.y - by, knob.w + 2 * by, knob.h + 2 * by);
    if picked {
        page.panel(ring(4), N::accent(), 13.0);
    }
    page.panel(ring(if picked { 2 } else { 1 }), [0, 0, 0, if picked { 255 } else { 200 }], 11.0);
    let (fill, ink) = if picked { (N::accent(), N::on_accent()) } else if set || over { (N::mark(), N::on_mark()) } else { (WHITE, N::bg()) };
    page.panel(knob, fill, 9.0);
    if d.0 > 18 {
        page.text(knob, &said, ink, 11.0, HAlign::Center);
    }

    if span.holds((cut.from + cut.to) / 2.0) {
        page.hit(Rect::new(knob.x.saturating_sub(2), knob.y - 3, knob.w + 4, knob.h + 6), r, act);
    }
    for (start, at, x) in [(true, cut.from - before, first), (false, cut.to + after, last)] {
        if set && span.holds(at) {
            page.hit(Rect::new(x.saturating_sub(5), y - 12, 10, 24), r, Act::MeetEnd(k, start));
        }
    }
    if cut.is_split() {
        page.hit(Rect::new(from.saturating_sub(5), r.y, 10, r.h), r, Act::Seam(k));
        return;
    }
    // Of a few pictures, its edges are still hit from beside it.
    let inside = 4.min((to - from) / 3);
    for (start, at, x) in [(true, cut.from, from.saturating_sub(6)), (false, cut.to, to - inside)] {
        if span.holds(at) {
            page.hit(Rect::new(x, r.y, 6 + inside, r.h), r, Act::CutEdge(k, start));
        }
    }
    page.hit(Rect::new(from, r.y, to - from, r.h), r, Act::PickCut(k));
}

/// The part that is on its way to another place, and that place.
fn carried(page: &mut Page, p: &Panel, of: &Source, shape: &Shape) {
    let Some((Hold::Carry { from, to, grip, at, moved: true }, _)) = p.hold else { return };
    let r = shape.strip;
    let spans = p.spans();
    for (a, b) in &spans {
        page.panel(shape.part(of, *a, *b), [0, 0, 0, 140], 0.0);
    }
    let ghost = shape.part(of, at - grip, at - grip + to - from);
    let mut fill = N::accent();
    fill[3] = 150;
    page.panel(Rect { y: r.y - 4, ..ghost }, fill, 8.0);
    let handle = Rect::new(ghost.x + 3, r.y - 2, ghost.w.saturating_sub(6), HANDLE);
    page.panel(handle, N::accent(), 5.0);
    if handle.w >= 60 {
        page.items.push(Item::Icon { rect: Rect::new(handle.x + 5, handle.y + 3, 10, 10), icon: Icon::Grip, color: N::on_accent() });
        page.text(Rect { w: handle.w - 5, ..handle }, &if spans.len() > 1 { format!("{} parts", spans.len()) } else { format!("{:.1} s", to - from) }, N::on_accent(), 10.5, HAlign::Right);
    }
    if let Some(x) = p.landing.filter(|at| shape.span(of).holds(*at)).map(|at| shape.part(of, at, at).x) {
        page.panel(Rect::new(x.saturating_sub(4), r.y - 9, 8, r.h + 18), [0, 0, 0, 160], 4.0);
        page.panel(Rect::new(x.saturating_sub(2), r.y - 7, 4, r.h + 14), WHITE, 2.0);
    }
}

/// The place under the pointer at `x`, with its time, down to `bottom`.
fn skimmed(page: &mut Page, at: f64, x: u32, shape: &Shape, bottom: u32) {
    let r = shape.ruler;
    page.panel(Rect::new(x.max(1) - 1, r.bottom(), 1, bottom - r.bottom()), [255, 255, 255, 170], 0.0);
    let said = fine_clock(at);
    let w = page.fonts.measure(Family::Sans, &said, 11.0, 0.0) + 14;
    let tag = Rect::new((x.saturating_sub(w / 2)).clamp(r.x, r.right() - w), r.y - 2, w, 17);
    page.panel(tag, N::fg(), 8.0);
    page.text(tag, &said, N::on_accent(), 11.0, HAlign::Center);
}

/// Which part of the clip the strip shows: pulled along, or by an end to show
/// more or less of it.
fn roll(page: &mut Page, of: &Source, shape: &Shape, now: f64) {
    let (r, span) = (shape.roll, shape.span(of));
    let far = |t: f64| r.x + (t / of.length * r.w as f64).round() as u32;
    // All the room there is: a bar so thin is hard to hit. (Clear of what is
    // pulled on the strip.)
    let room = 4.min(r.y - shape.lanes.bottom());
    let area = |x: u32, w: u32| Rect::new(x, r.y - room, w, r.h + 2 * room);
    page.panel(r, N::track(), r.h as f32 / 2.0);
    // Never too small to be taken hold of.
    let wide = (far(span.1) - far(span.0)).max(24);
    let part = Rect::new(far(span.0).min(r.right() - wide), r.y, wide, r.h);
    let over = [Act::Roll, Act::RollEnd(true), Act::RollEnd(false)].into_iter().any(|a| page.over(a));
    let fill = if shape.span.is_some() || over { N::level() } else { N::dot() };
    page.panel(part, fill, r.h as f32 / 2.0);
    for (start, x) in [(true, part.x), (false, part.right() - 8)] {
        let act = Act::RollEnd(start);
        let d = if page.over(act) { 12 } else { 8 };
        if over {
            let (cx, cy) = (x + 4, r.y + r.h / 2);
            page.panel(Rect::new(cx - d / 2, cy - d / 2, d, d), N::fg(), d as f32 / 2.0);
        }
        page.hit(area(x, 8), r, act);
    }
    page.panel(Rect::new(far(now).clamp(r.x + 1, r.right() - 1) - 1, r.y, 2, r.h), WHITE, 0.0);
    for (a, b) in [(r.x, part.x), (part.x + 8, part.right() - 8), (part.right(), r.right())] {
        page.hit(area(a, b.saturating_sub(a)), r, Act::Roll);
    }
}
