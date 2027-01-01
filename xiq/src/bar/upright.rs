//! The classic bars at the screen's sides: what is in one at the top or the
//! bottom from left to right is here from the top down, each part as high as it
//! needs and in the middle of the bar's width. A text that names something has
//! no room beside its icon, and neither has the window's title; the clock and
//! the date are in lines, and of the song there is a note, which its panel comes
//! out of.
//!
//! Pure, as `bar::full`, which has all that is the same for every edge.

use crate::app::Hit;
use crate::bar::along::stretches;
use crate::bar::full::{self, body, frame, panel, Laid, CLOCK_SIZE, PAD};
use crate::bar::notch::{fade, mix, REC_DOT};
use crate::bar::parts::{Part, Parts, Side, Slot};
use crate::bar::status::{mark, percent, Place, Show, BAT_H, BAT_W, ICON, MARK, NEAR, TEXT, TRAY_GAP};
use crate::config as N;
use crate::model::Target;
use crate::ui::render::fb::Rect;
use crate::ui::render::font::Family;
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item};

/// What a text keeps free at each side of the bar.
const CLEAR: u32 = 2;

/// A line of text, as it would be with all the room it wants.
struct Line<'a> {
    text: &'a str,
    size: f32,
    family: Family,
    tracking: f32,
    color: [u8; 4],
}

/// Of a date like "TUE · DEC 29", the day of the week and that of the month.
fn days(date: &str) -> (&str, Option<&str>) {
    let mut words = date.split([' ', '·']).filter(|w| !w.is_empty());
    (words.next().unwrap_or(""), words.next_back())
}

impl Show<'_> {
    /// As high as the bar is wide, in the middle of which it is.
    fn across(&self, y: u32, at: Place, w: u32, h: u32) -> Rect {
        Rect::new(at.y + at.h.saturating_sub(w) / 2, y, w, h)
    }

    /// Draws a part from `y` on; how high it is. 0: there is nothing to show.
    /// (`at` has the bar's left and its width.)
    pub(super) fn upright_part(&self, out: &mut Vec<Item>, slot: Slot, y: u32, at: Place) -> u32 {
        let (from, a) = (out.len(), self.look.alpha);
        let h = match slot.part {
            Part::Launcher => {
                let s = self.size.px(MARK);
                out.extend(mark(self.across(y, at, s, s), a));
                s
            }
            Part::Workspaces => self.dots(out, y, at),
            Part::NewWindows => match self.model.comp.floats_on(self.output) {
                None => 0,
                Some(floats) => {
                    let (icon, color) = if floats { (Icon::Floating, N::accent()) } else { (Icon::Columns, N::fg()) };
                    let h = self.sign(out, y, at, icon, color, None);
                    out.push(panel(self.across(y, at, 6, h), None, 0.0, Some(Target::NewWindows)));
                    h
                }
            },
            Part::Title => 0,
            Part::Clock => {
                let lines = self.model.clock.split(':').filter(|t| !t.is_empty());
                self.lines(out, y, at, Target::Time, lines.map(|text| Line { text, size: self.size.scaled(CLOCK_SIZE), family: Family::Mono, tracking: 0.0, color: N::fg() }))
            }
            Part::Date => {
                let (week, month) = days(&self.model.date);
                let lines = [Some(week).filter(|w| !w.is_empty()), month].into_iter().flatten();
                self.lines(out, y, at, Target::Date, lines.map(|text| Line { text, size: self.size.scaled(N::DATE_SIZE), family: Family::Sans, tracking: 1.0, color: N::dim() }))
            }
            Part::Tray => self.icons(out, y, at),
            Part::Volume => self.column(out, y, at, self.look.vol, mix(N::accent(), N::ERROR, self.look.mute), Target::Volume),
            Part::Brightness if self.model.has_backlight => {
                let icon = self.sign(out, y, at, Icon::Sun, N::fg(), None) + self.size.px(NEAR);
                icon + self.column(out, y + icon, at, self.look.bright, mix(N::accent(), N::NIGHT_TINT, self.look.night), Target::Brightness)
            }
            Part::Brightness => 0,
            Part::Sound => {
                let icon = if self.model.muted { Icon::SpeakerMuted } else { Icon::Speaker };
                self.sign(out, y, at, icon, N::fg(), (slot.text && !self.model.muted).then(|| percent(self.model.vol)))
            }
            Part::Net => {
                let (icon, on, _) = self.net();
                self.sign(out, y, at, icon, if on { N::fg() } else { N::dot() }, None)
            }
            Part::Bluetooth => self.bluetooth().map_or(0, |(color, _)| self.sign(out, y, at, Icon::Bluetooth, color, None)),
            Part::Battery => self.charge(out, y, at, slot.text),
            Part::Pulse if self.model.has_pulse => {
                let s = self.size.px(ICON);
                out.push(self.heart(self.across(y, at, s, s)));
                s
            }
            Part::Pulse => 0,
            Part::System => {
                let s = self.size.px(N::SYS_DOT);
                let color = mix(N::dot(), N::accent(), self.look.lit[Part::System as usize]);
                out.push(panel(self.across(y, at, s, s), Some(fade(color, a)), s as f32 / 2.0, None));
                s
            }
        };
        if let Some(target) = slot.part.opens().filter(|_| h > 0) {
            self.opens(out, from, (slot.part, target), (y, h), at);
        }
        h
    }

    /// Makes what is drawn from `from` on, `h` high at `y`, open something: lit
    /// while that is open, with a line at the screen's side while it stays.
    fn opens(&self, out: &mut Vec<Item>, from: usize, (part, target): (Part, Target), (y, h): (u32, u32), at: Place) {
        let (lit, a) = (self.look.lit[part as usize], self.look.alpha);
        if lit > 0.0 && part != Part::System {
            let (more, w) = (self.size.px(6), at.h.saturating_sub(6).min(self.size.px(30)));
            let top = y.saturating_sub(more);
            let r = self.across(top, at, w, y + h + more - top);
            out.insert(from, panel(r, Some(fade(N::hover_tint(), lit * a)), (r.w.min(r.h) as f32 / 2.0).min(self.size.scaled(14.0)), None));
        }
        if self.pinned == Some(part) {
            let long = h.min(self.size.px(16));
            // (At its inner side, as the line below an icon is at the bottom.)
            let x = if self.at == crate::ui::scene::ScreenEdge::Left { at.y + at.h - 4 } else { at.y + 2 };
            out.push(panel(Rect::new(x, y + (h - long) / 2, 2, long), Some(fade(N::accent(), a)), 1.0, None));
        }
        out.push(panel(self.across(y, at, 6, h), None, 0.0, Some(target)));
    }

    /// An icon, with a short text under it.
    fn sign(&self, out: &mut Vec<Item>, y: u32, at: Place, icon: Icon, color: [u8; 4], says: Option<String>) -> u32 {
        let s = self.size.px(ICON);
        out.push(Item::Icon { rect: self.across(y, at, s, s), icon, color: fade(color, self.look.alpha) });
        s + says.map_or(0, |says| self.small(out, y + s, at, &says, color))
    }

    /// What is told under an icon that ends at `y`; how much further it reaches.
    fn small(&self, out: &mut Vec<Item>, y: u32, at: Place, text: &str, color: [u8; 4]) -> u32 {
        let gap = self.size.px(3);
        gap + self.line(out, y + gap, at, None, Line { text, size: self.size.scaled(TEXT - 2.0), family: Family::Sans, tracking: 0.0, color })
    }

    /// A line of text, smaller where it would be wider than the bar.
    fn line(&self, out: &mut Vec<Item>, y: u32, at: Place, tag: Option<Target>, l: Line) -> u32 {
        let room = at.h.saturating_sub(2 * CLEAR);
        let wants = self.fonts.measure(l.family, l.text, l.size, l.tracking);
        let less = (room as f32 / wants.max(1) as f32).min(1.0);
        // (As high as without: what is measured aside is as high as what is drawn.)
        let (size, h) = (l.size * less, (l.size * 1.25).round() as u32);
        out.push(Item::Text {
            rect: Rect::new(at.y, y, at.h, h),
            text: l.text.into(),
            color: fade(l.color, self.look.alpha),
            size,
            family: l.family,
            tracking: l.tracking * less,
            halign: HAlign::Center,
            valign: Align::Center,
            clip: false,
            tag,
        });
        h
    }

    /// This monitor's workspaces, as `Show::workspaces` has them in a row.
    fn dots(&self, out: &mut Vec<Item>, y: u32, at: Place) -> u32 {
        let (mut dy, mut whole) = (y, 0);
        for ws in self.model.comp.on_output_named(self.output) {
            let (act, hov) = self.look.ws.get(&ws.id).map_or((ws.active as u8 as f32, 0.0), |w| (w.active.value(), w.hover.value()));
            let long = (N::WS_DOT as f32 + (N::WS_ACTIVE - N::WS_DOT) as f32 * act).round() as u32;
            let color = if ws.urgent { N::ERROR } else { mix(N::dot(), N::HOVER, hov) };
            out.push(panel(self.across(dy, at, N::WS_H, long), Some(fade(color, self.look.alpha)), (N::WS_H / 2) as f32, Some(Target::Workspace(ws.id))));
            dy += long + N::WS_GAP;
            whole += if ws.active { N::WS_ACTIVE } else { N::WS_DOT } + N::WS_GAP;
        }
        whole.saturating_sub(N::WS_GAP)
    }

    fn icons(&self, out: &mut Vec<Item>, y: u32, at: Place) -> u32 {
        let (ic, gap) = (crate::services::tray::ICON, self.size.px(TRAY_GAP));
        for (i, t) in self.tray.iter().enumerate() {
            let r = self.across(y + i as u32 * (ic + gap), at, ic, ic);
            match &t.px {
                Some(px) => out.push(Item::Image { rect: r, radius: 0.0, px: px.clone() }),
                None => out.push(Item::Pill { x: (r.x + ic / 2 - 4) as f32, y: (r.y + ic / 2 - 4) as f32, w: 8.0, h: 8.0, color: fade(N::dim(), self.look.alpha) }),
            }
            out.push(panel(r, None, 0.0, Some(Target::Tray(i as u8))));
        }
        (self.tray.len() as u32 * (ic + gap)).saturating_sub(gap)
    }

    /// A level, which fills from below: its track is where it is dragged.
    fn column(&self, out: &mut Vec<Item>, y: u32, at: Place, frac: f32, fill: [u8; 4], target: Target) -> u32 {
        let (w, h) = (self.size.px(N::WS_H), self.size.px(N::LVL_W));
        let (r, round, a) = (self.across(y, at, w, h), w as f32 / 2.0, self.look.alpha);
        out.push(panel(r, Some(fade(N::dot(), a)), round, Some(target)));
        let filled = ((h as f32 * frac.clamp(0.0, 1.0)) as u32).min(h);
        if filled > 0 {
            out.push(panel(Rect::new(r.x, y + h - filled, w, filled), Some(fade(fill, a)), round, None));
        }
        h
    }

    /// The battery, on its foot: its nub is on top.
    fn charge(&self, out: &mut Vec<Item>, y: u32, at: Place, text: bool) -> u32 {
        let Some((charge, charging)) = self.stats.battery else { return 0 };
        let (px, a) = (|v| self.size.px(v), self.look.alpha);
        let mut h = 0;
        if charging {
            let s = px(12);
            out.push(Item::Icon { rect: self.across(y, at, s, s), icon: Icon::Bolt, color: fade(N::accent(), a) });
            h += s + px(3);
        }
        let (bw, bh, inset) = (px(BAT_H), px(BAT_W), px(2));
        out.push(panel(self.across(y + h, at, px(6), px(2)), Some(fade(N::dot(), a)), 1.0, None));
        h += px(2);
        let r = self.across(y + h, at, bw, bh);
        out.push(panel(r, Some(fade(N::dot(), a)), self.size.scaled(3.0), None));
        let filled = ((bh - 2 * inset) as f32 * charge.clamp(0.0, 1.0)).round() as u32;
        if filled > 0 {
            let color = if charge < 0.15 && !charging { N::ERROR } else { N::fg() };
            out.push(panel(Rect::new(r.x + inset, r.bottom() - inset - filled, bw - 2 * inset, filled), Some(fade(color, a)), 1.5, None));
        }
        h += bh;
        if text {
            h += self.small(out, y + h, at, &percent(charge), N::fg());
        }
        h
    }

    /// Lines under each other, which the calendar opens for; how high they are.
    fn lines<'a>(&self, out: &mut Vec<Item>, y: u32, at: Place, target: Target, lines: impl Iterator<Item = Line<'a>>) -> u32 {
        lines.fold(0, |h, line| h + self.line(out, y + h, at, N::CALENDAR.then_some(target), line))
    }

    /// What is told of a recording, from `y` on; how high that is.
    fn recording(&self, out: &mut Vec<Item>, y: u32, at: Place) -> u32 {
        let Some(told) = &self.model.recording else { return 0 };
        let (tag, gap) = (Some(Target::Recording), self.size.px(NEAR));
        out.push(panel(self.across(y + gap, at, REC_DOT, REC_DOT), Some(fade(N::RECORDING, self.look.alpha)), REC_DOT as f32 / 2.0, tag));
        let h = gap + REC_DOT + self.size.px(3);
        h + self.line(out, y + h, at, tag, Line { text: told, size: 12.0, family: Family::Mono, tracking: 0.0, color: N::fg() })
    }
}

/// A bar at one of the screen's sides, which is `high`, with a note of the song,
/// faded in as far as that.
pub(super) fn layout(v: &Show, parts: &Parts, song: Option<f32>, high: u32) -> Laid {
    let (flat, radius) = frame(v.style, high, v.size);
    // (Its left and its width, where one at the top has its top and height.)
    let bar = full::turn(v.at, v.size.h(), flat);
    let at = |outer, room| Place { y: bar.x, h: bar.w, outer, room };
    let (note, told) = (v.size.px(ICON), v.recording(&mut Vec::new(), 0, at(0, 0)));
    let along = stretches(v, parts, (flat.x, flat.w), high, told, |room| song.filter(|_| room >= note).map(|shown| (shown, note)));

    let mut items = v.draw(&along.parts, along.middle.0, at(0, 0));
    v.recording(&mut items, along.middle.0 + along.parts.whole, at(0, 0));
    let mut pieces = vec![(along.middle.0, along.middle.1, 1.0)];
    let mut np_zone = None;
    if let Some((shown, (y, _))) = along.song {
        items.push(Item::Icon { rect: v.across(y, at(0, 0), note, note), icon: Icon::Notes, color: fade(N::dim(), v.look.alpha * shown) });
        np_zone = Some(Rect::new(0, y.saturating_sub(8), v.size.h(), note + 16));
        pieces.push((y, note, shown));
    }
    let (outer, end) = (along.bar.0 + PAD, (along.bar.0 + along.bar.1).saturating_sub(PAD));
    let (upper, uh) = v.lay(parts, Side::Left, at(outer, along.inner[0].saturating_sub(outer)));
    let (lower, lh) = v.lay(parts, Side::Right, at(end, end.saturating_sub(along.inner[1])));
    items.extend(upper);
    items.extend(lower);
    pieces.extend([(outer, uh, 1.0), (end - lh, lh, 1.0)]);
    let (shapes, holds) = body(v, high, (Rect { x: along.bar.0, w: along.bar.1, ..flat }, radius), pieces);
    items.splice(0..0, shapes.iter().cloned());
    Laid { hours: full::hours(v, &items), items, shapes, holds, middle: along.middle, np_zone }
}

/// Pointer targets, as `notch::hit_targets` has them of a bar that is `wide`:
/// each takes all of that, and half of what is between it and the next.
pub fn hit_targets(items: &[Item], wide: u32) -> Vec<Hit> {
    let hit = |rect: &Rect, target: Target| {
        let pad = match target {
            Target::Workspace(_) => N::WS_GAP / 2,
            Target::Date | Target::Time | Target::Recording => 0,
            _ => N::LVL_GAP / 2,
        };
        let top = rect.y.saturating_sub(pad);
        Hit { area: Rect::new(0, top, wide, rect.bottom() + pad - top), track: *rect, target }
    };
    let of = |it: &Item| match it {
        Item::Panel { rect, tag: Some(target), .. } | Item::Text { rect, tag: Some(target), .. } => Some(hit(rect, *target)),
        _ => None,
    };
    items.iter().filter_map(of).collect()
}

#[cfg(test)]
#[path = "upright_tests.rs"]
mod tests;
