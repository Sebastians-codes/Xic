//! What a bar shows at its sides and in its middle (`bar::parts`): the
//! workspaces, the window's title, the clock and the date, the tray, the levels,
//! and the icons that the popups hang under. Both kinds of bar draw theirs here.
//!
//! In a bar at the screen's side they stand on top of each other
//! (`bar::upright`): what goes along the bar goes down the screen there, and a
//! part is as long as it is high.
//!
//! Pure: display items in the bar's coordinates. What has no room beside the
//! middle is left out, what tells least first ([`Show::fit`]).

use crate::bar::full::{self, net_kind, Net, CLOCK_GAP, CLOCK_SIZE};
use crate::bar::heart;
use crate::bar::notch::{fade, mix, Look};
use crate::bar::parts::{Part, Parts, Side, Slot};
use crate::bar::size::Size;
use crate::bar::syspanel::TrayIcon;
use crate::config as N;
use crate::model::{BarModel, Target};
use crate::services::sys::{Snapshot, Stats};
use crate::ui::render::fb::Rect;
use crate::ui::render::font::{Family, FontSet};
use crate::ui::render::path::Icon;
use crate::ui::scene::{Align, HAlign, Item, ScreenEdge, Style};

pub(super) const ICON: u32 = 16;
pub(super) const MARK: u32 = 18;
pub(super) const TEXT: f32 = 12.0;
/// Between two parts, between an icon and what belongs to it, and between
/// two tray icons.
const GAP: u32 = 18;
pub(super) const NEAR: u32 = 8;
pub(super) const TRAY_GAP: u32 = 10;
/// The battery: its body, and the nub on its right.
pub(super) const BAT_W: u32 = 22;
pub(super) const BAT_H: u32 = 11;
/// The longest a title gets, and the shortest that is worth showing.
const TITLE_MAX: u32 = 420;
const TITLE_MIN: u32 = 60;
/// The longest a network's or a device's name gets.
const NAME_MAX: u32 = 140;

/// Everything the sides show.
pub struct Show<'a> {
    pub model: &'a BarModel,
    pub look: &'a Look<'a>,
    pub output: &'a str,
    pub stats: &'a Stats,
    pub snap: &'a Snapshot,
    pub tray: &'a [TrayIcon],
    pub title: Option<&'a str>,
    pub style: u8,
    pub size: Size,
    /// The screen's edge that the bar is at.
    pub at: ScreenEdge,
    /// The icon whose popup stays open.
    pub pinned: Option<Part>,
    pub fonts: &'a FontSet,
}

/// Where a side is: the bar's top and height there, its outer end, and how
/// far from that it may reach. (Of an upright bar, its left and its width.)
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub y: u32,
    pub h: u32,
    pub outer: u32,
    pub room: u32,
}

/// xic's mark, which the launcher has for an icon: two columns that lean over
/// each other, the one in front in the accent.
pub fn mark(rect: Rect, alpha: f32) -> [Item; 2] {
    let behind = if N::accents::several() { N::level() } else { N::fg() };
    [(Icon::MarkBehind, behind), (Icon::Mark, N::accent())].map(|(icon, color)| Item::Icon { rect, icon, color: fade(color, alpha) })
}

/// The parts there is room for, how long the title among them may be, and how
/// long they are together.
pub(super) struct Fitting {
    slots: Vec<Slot>,
    title: u32,
    pub whole: u32,
}

impl Show<'_> {
    /// A side's items, and how far they reach from its outer end.
    pub fn lay(&self, parts: &Parts, side: Side, at: Place) -> (Vec<Item>, u32) {
        let fitting = self.fit(parts, side, at.room);
        let from = if side == Side::Right { at.outer - fitting.whole } else { at.outer };
        (self.draw(&fitting, from, at), fitting.whole)
    }

    /// Those parts, from there on.
    pub(super) fn draw(&self, fitting: &Fitting, from: u32, at: Place) -> Vec<Item> {
        let (mut x, mut out) = (from, Vec::new());
        for (i, slot) in fitting.slots.iter().enumerate() {
            x += self.part(&mut out, *slot, x, at, fitting.title);
            x += fitting.slots.get(i + 1).map_or(0, |next| self.gap(slot.part, next.part));
        }
        out
    }

    /// How far a side reaches from its outer end where there is room for all of
    /// it, the title aside.
    pub fn whole(&self, parts: &Parts, side: Side) -> u32 {
        let all: Vec<Slot> = self.there(parts, side).into_iter().filter(|s| s.part != Part::Title).collect();
        self.reach(&all, 0)
    }

    /// A side's parts that have something to show.
    fn there(&self, parts: &Parts, side: Side) -> Vec<Slot> {
        let there = |s: &Slot| s.shown && (s.part != Part::Title || !self.at.upright()) && self.width(*s, TITLE_MIN) > 0;
        parts.seen(side, self.style).filter(there).collect()
    }

    /// Those of a side's parts that fit, and how long the title may be. What
    /// does not fit goes, one after the other: the title, the texts beside the
    /// icons, the tray (the system popup has it too), the heart, the levels, the date, and
    /// then the icons from the middle on (of the middle, from its right). The
    /// clock is the last.
    pub(super) fn fit(&self, parts: &Parts, side: Side, room: u32) -> Fitting {
        let mut all = self.there(parts, side);
        let title = (room.saturating_sub(self.reach(&all, 0))).min(self.size.px(TITLE_MAX));
        if title >= TITLE_MIN {
            return Fitting { whole: self.reach(&all, title), slots: all, title };
        }
        all.retain(|s| s.part != Part::Title);
        // From the middle on.
        let inner = |all: &[Slot], is: &dyn Fn(&Slot) -> bool| match side {
            Side::Left | Side::Middle => all.iter().rposition(is),
            Side::Right => all.iter().position(is),
        };
        while self.reach(&all, 0) > room {
            let gone = [Part::Tray, Part::Pulse, Part::Brightness, Part::Volume, Part::Date];
            if let Some(i) = inner(&all, &|s| s.text && s.part.has_text()) {
                all[i].text = false;
            } else if let Some(i) = gone.iter().find_map(|p| all.iter().position(|s| s.part == *p)) {
                all.remove(i);
            } else if let Some(i) = inner(&all, &|s| s.part != Part::Clock) {
                all.remove(i);
            } else {
                all.clear();
            }
        }
        Fitting { whole: self.reach(&all, 0), slots: all, title: 0 }
    }

    fn reach(&self, slots: &[Slot], title: u32) -> u32 {
        let gaps: u32 = slots.windows(2).map(|w| self.gap(w[0].part, w[1].part)).sum();
        slots.iter().map(|s| self.width(*s, title)).sum::<u32>() + gaps
    }

    fn width(&self, slot: Slot, title: u32) -> u32 {
        // (Drawn aside: what is drawn is what is measured.)
        self.part(&mut Vec::new(), slot, 1000, Place { y: 0, h: 60, outer: 0, room: 0 }, title)
    }

    fn gap(&self, a: Part, b: Part) -> u32 {
        match (a, b) {
            // The speaker belongs to the level right of it.
            (Part::Sound, Part::Volume) => self.size.px(NEAR),
            (Part::Clock, Part::Date) | (Part::Date, Part::Clock) if self.at.upright() => self.size.px(CLOCK_GAP) / 2,
            (Part::Clock, Part::Date) | (Part::Date, Part::Clock) => self.size.px(CLOCK_GAP),
            _ => self.size.px(GAP),
        }
    }

    /// Draws a part from `x` on; how wide it is. 0: there is nothing to show.
    fn part(&self, out: &mut Vec<Item>, slot: Slot, x: u32, at: Place, title: u32) -> u32 {
        if self.at.upright() {
            return self.upright_part(out, slot, x, at);
        }
        let from = out.len();
        let w = match slot.part {
            Part::Launcher => self.mark(out, x, at),
            Part::Workspaces => self.workspaces(out, x, at),
            Part::NewWindows => self.new_windows(out, x, at, slot.text),
            Part::Title => self.title(out, x, at, title),
            Part::Clock => self.hour(out, x, at, &self.model.clock, Target::Time),
            Part::Date => self.hour(out, x, at, &self.model.date, Target::Date),
            Part::Tray => self.tray(out, x, at),
            Part::Volume => {
                // Muted: the level stays, red (so "muted" and "0%" differ).
                self.level(out, x, at, self.look.vol, mix(N::level(), N::ERROR, self.look.mute), Target::Volume)
            }
            Part::Brightness if self.model.has_backlight => {
                let icon = self.icon(out, x, at, Icon::Sun, N::fg()) + self.size.px(NEAR);
                // Night light on tints the level warm.
                let tint = mix(N::mark(), N::NIGHT_TINT, self.look.night);
                icon + self.level(out, x + icon, at, self.look.bright, tint, Target::Brightness)
            }
            Part::Brightness => 0,
            Part::Sound => {
                let icon = if self.model.muted { Icon::SpeakerMuted } else { Icon::Speaker };
                let says = if self.model.muted { "muted".into() } else { percent(self.model.vol) };
                self.told(out, x, at, icon, N::fg(), slot.text.then_some(says))
            }
            Part::Net => {
                let (icon, on, says) = self.net();
                self.told(out, x, at, icon, if on { N::fg() } else { N::dot() }, slot.text.then_some(says))
            }
            Part::Bluetooth => match self.bluetooth() {
                None => 0,
                Some((color, device)) => self.told(out, x, at, Icon::Bluetooth, color, device.filter(|_| slot.text)),
            },
            Part::Battery => self.battery(out, x, at, slot.text),
            Part::Pulse if self.model.has_pulse => {
                let s = self.size.px(ICON);
                out.push(self.heart(Rect::new(x, at.y + (at.h - s) / 2, s, s)));
                s
            }
            Part::Pulse => 0,
            Part::System => self.dot(out, x, at),
        };
        if let Some(target) = slot.part.opens().filter(|_| w > 0) {
            self.opener(out, from, slot.part, target, Rect::new(x, at.y, w, at.h));
        }
        w
    }

    /// Makes what is drawn from `from` on the icon something opens from: a target, lit
    /// while that is open, with a line below while it stays open.
    fn opener(&self, out: &mut Vec<Item>, from: usize, part: Part, target: Target, at: Rect) {
        let lit = self.look.lit[part as usize];
        if lit > 0.0 && part != Part::System {
            let (more, h) = (self.size.px(7), at.h.saturating_sub(10).min(self.size.px(28)));
            let x = at.x.saturating_sub(more);
            let r = Rect::new(x, at.y + (at.h - h) / 2, at.right() + more - x, h);
            out.insert(from, panel(r, Some(fade(N::hover_tint(), lit * self.look.alpha)), h as f32 / 2.0, None));
        }
        if self.pinned == Some(part) {
            let w = at.w.min(self.size.px(16));
            let r = Rect::new(at.x + (at.w - w) / 2, at.bottom() - 4, w, 2);
            out.push(panel(r, Some(fade(N::accent(), self.look.alpha)), 1.0, None));
        }
        out.push(panel(Rect::new(at.x, at.y + at.h / 2 - 3, at.w, 6), None, 0.0, Some(target)));
    }

    fn mark(&self, out: &mut Vec<Item>, x: u32, at: Place) -> u32 {
        let s = self.size.px(MARK);
        out.extend(mark(Rect::new(x, at.y + at.h.saturating_sub(s) / 2, s, s), self.look.alpha));
        s
    }

    /// This monitor's workspace dots (the accent pill slides over them: `app`
    /// adds it). As wide as they come to be, so that what follows rests while
    /// one grows and another shrinks.
    fn workspaces(&self, out: &mut Vec<Item>, x: u32, at: Place) -> u32 {
        let (mut dx, mut whole) = (x, 0);
        for ws in self.model.comp.on_output_named(self.output) {
            let (act, hov) = self.look.ws.get(&ws.id).map_or((ws.active as u8 as f32, 0.0), |w| (w.active.value(), w.hover.value()));
            let w = (N::WS_DOT as f32 + (N::WS_ACTIVE - N::WS_DOT) as f32 * act).round() as u32;
            let color = if ws.urgent { N::ERROR } else { mix(N::dot(), N::HOVER, hov) };
            let r = Rect::new(dx, at.y + (at.h - N::WS_H) / 2, w, N::WS_H);
            out.push(panel(r, Some(fade(color, self.look.alpha)), (N::WS_H / 2) as f32, Some(Target::Workspace(ws.id))));
            dx += w + N::WS_GAP;
            whole += if ws.active { N::WS_ACTIVE } else { N::WS_DOT } + N::WS_GAP;
        }
        whole.saturating_sub(N::WS_GAP)
    }

    /// What windows are on the workspace that shows, where that can be chosen.
    fn new_windows(&self, out: &mut Vec<Item>, x: u32, at: Place, text: bool) -> u32 {
        let Some(floats) = self.model.comp.floats_on(self.output) else { return 0 };
        let (icon, color, says) = if floats { (Icon::Floating, N::mark(), "floating") } else { (Icon::Columns, N::fg(), "tiling") };
        let w = self.told(out, x, at, icon, color, text.then(|| says.into()));
        out.push(panel(Rect::new(x, at.y + at.h / 2 - 3, w, 6), None, 0.0, Some(Target::NewWindows)));
        w
    }

    fn title(&self, out: &mut Vec<Item>, x: u32, at: Place, room: u32) -> u32 {
        let Some(title) = self.title.filter(|t| !t.is_empty() && room > 0) else { return 0 };
        self.text(out, x, at, title, N::dim(), room)
    }

    /// The clock or the date: hovering it opens the calendar.
    fn hour(&self, out: &mut Vec<Item>, x: u32, at: Place, text: &str, target: Target) -> u32 {
        let (size, family, tracking, color) = match target {
            Target::Time => (CLOCK_SIZE, Family::Mono, 0.0, N::fg()),
            _ => (N::DATE_SIZE, Family::Sans, N::DATE_TRACK, N::dim()),
        };
        let size = self.size.scaled(size);
        let w = self.fonts.measure(family, text, size, tracking);
        let r = Rect::new(x, at.y, w + 2, at.h);
        out.push(full::text(r, text.into(), fade(color, self.look.alpha), size, family, tracking, N::CALENDAR.then_some(target)));
        w
    }

    fn tray(&self, out: &mut Vec<Item>, x: u32, at: Place) -> u32 {
        let (ic, gap) = (crate::services::tray::ICON, self.size.px(TRAY_GAP));
        for (i, t) in self.tray.iter().enumerate() {
            let r = Rect::new(x + i as u32 * (ic + gap), at.y + (at.h - ic) / 2, ic, ic);
            match &t.px {
                Some(px) => out.push(Item::Image { rect: r, radius: 0.0, px: px.clone() }),
                None => {
                    let (x, y) = ((r.x + ic / 2 - 4) as f32, (r.y + ic / 2 - 4) as f32);
                    out.push(Item::Pill { x, y, w: 8.0, h: 8.0, color: fade(N::dim(), self.look.alpha) });
                }
            }
            out.push(panel(r, None, 0.0, Some(Target::Tray(i as u8))));
        }
        (self.tray.len() as u32 * (ic + gap)).saturating_sub(gap)
    }

    /// A level: its track, which is where the pointer drags it, and its fill.
    fn level(&self, out: &mut Vec<Item>, x: u32, at: Place, frac: f32, fill: [u8; 4], target: Target) -> u32 {
        let (w, h) = (self.size.px(N::LVL_W), self.size.px(N::WS_H));
        let (y, r, a) = (at.y + (at.h - h) / 2, h as f32 / 2.0, self.look.alpha);
        out.push(panel(Rect::new(x, y, w, h), Some(fade(N::dot(), a)), r, Some(target)));
        let filled = ((w as f32 * frac.clamp(0.0, 1.0)) as u32).min(w);
        if filled > 0 {
            out.push(panel(Rect::new(x, y, filled, h), Some(fade(fill, a)), r, None));
        }
        w
    }

    /// An icon, with what is told beside it.
    fn told(&self, out: &mut Vec<Item>, x: u32, at: Place, icon: Icon, color: [u8; 4], says: Option<String>) -> u32 {
        let w = self.icon(out, x, at, icon, color);
        let Some(says) = says.filter(|s| !s.is_empty()) else { return w };
        let w = w + self.size.px(6);
        w + self.text(out, x + w, at, &says, color, self.size.px(NAME_MAX))
    }

    /// The heart, which has the room of an icon at rest and grows out of it with each beat.
    pub(super) fn heart(&self, rest: Rect) -> Item {
        let look = self.look.heart;
        let more = (rest.w as f32 * heart::SWELL / 2.0).ceil() as u32;
        let rect = Rect::new(rest.x.saturating_sub(more), rest.y.saturating_sub(more), rest.w + 2 * more, rest.h + 2 * more);
        Item::Swelling { rect, icon: Icon::Heart, size: rest.w as f32 * (1.0 + look.swell), color: fade(heart::color(look.rate), self.look.alpha) }
    }

    fn icon(&self, out: &mut Vec<Item>, x: u32, at: Place, icon: Icon, color: [u8; 4]) -> u32 {
        let s = self.size.px(ICON);
        out.push(Item::Icon { rect: Rect::new(x, at.y + (at.h - s) / 2, s, s), icon, color: fade(color, self.look.alpha) });
        s
    }

    fn text(&self, out: &mut Vec<Item>, x: u32, at: Place, text: &str, color: [u8; 4], most: u32) -> u32 {
        let size = self.size.scaled(TEXT);
        let text = self.fonts.elide(Family::Sans, text, size, most);
        let w = self.fonts.measure(Family::Sans, &text, size, 0.0);
        out.push(Item::Text {
            rect: Rect::new(x, at.y, w + 2, at.h),
            text,
            color: fade(color, self.look.alpha),
            size,
            family: Family::Sans,
            tracking: 0.0,
            halign: HAlign::Left,
            valign: Align::Center,
            clip: false,
            tag: None,
        });
        w
    }

    /// Bluetooth's colour, where the machine has it, and the device that is
    /// connected.
    pub(super) fn bluetooth(&self) -> Option<([u8; 4], Option<String>)> {
        let on = self.snap.bt_on?;
        let device = self.snap.bt.iter().find(|d| d.connected).filter(|_| on);
        let color = if device.is_some() { N::fg() } else if on { N::dim() } else { N::dot() };
        Some((color, device.map(|d| d.name.clone())))
    }

    /// How the machine is online: over a cable where the way out is one, else
    /// over the network it is connected to.
    pub(super) fn net(&self) -> (Icon, bool, String) {
        let route = self.stats.route.as_str();
        let cable = route.starts_with("en") || route.starts_with("eth");
        let network = self.snap.nets.iter().find(|n| n.connected).filter(|_| !cable);
        match (network, net_kind(route)) {
            (Some(n), _) => (Icon::Wifi, true, n.ssid.clone()),
            (None, Net::Wifi) => (Icon::Wifi, true, "wifi".into()),
            (None, Net::Wired) => (Icon::Ethernet, true, "wired".into()),
            (None, Net::Offline) => (Icon::Wifi, false, "offline".into()),
        }
    }

    fn battery(&self, out: &mut Vec<Item>, x: u32, at: Place, text: bool) -> u32 {
        let Some((charge, charging)) = self.stats.battery else { return 0 };
        let (px, a, cy) = (|v| self.size.px(v), self.look.alpha, at.y + at.h / 2);
        let mut w = 0;
        if charging {
            let s = px(12);
            out.push(Item::Icon { rect: Rect::new(x, cy - s / 2, s, s), icon: Icon::Bolt, color: fade(N::mark(), a) });
            w += s + px(4);
        }
        // The body, the charge in it, and the nub.
        let (bw, bh, inset) = (px(BAT_W), px(BAT_H), px(2));
        let (bx, by) = (x + w, cy - bh / 2);
        out.push(panel(Rect::new(bx, by, bw, bh), Some(fade(N::dot(), a)), self.size.scaled(3.0), None));
        let filled = ((bw - 2 * inset) as f32 * charge.clamp(0.0, 1.0)).round() as u32;
        if filled > 0 {
            let color = if charge < 0.15 && !charging { N::ERROR } else { N::fg() };
            out.push(panel(Rect::new(bx + inset, by + inset, filled, bh - 2 * inset), Some(fade(color, a)), 1.5, None));
        }
        out.push(panel(Rect::new(bx + bw, cy - px(3), px(2), px(6)), Some(fade(N::dot(), a)), 1.0, None));
        w += bw + px(2);
        if text {
            w += px(5);
            w += self.text(out, x + w, at, &percent(charge), N::fg(), px(NAME_MAX));
        }
        w
    }

    /// The system popup's dot.
    fn dot(&self, out: &mut Vec<Item>, x: u32, at: Place) -> u32 {
        let s = self.size.px(N::SYS_DOT);
        let color = mix(N::dot(), N::accent(), self.look.lit[Part::System as usize]);
        out.push(panel(Rect::new(x, at.y + (at.h - s) / 2, s, s), Some(fade(color, self.look.alpha)), s as f32 / 2.0, None));
        s
    }
}

/// Where the popup of an icon among `items` is to hang: the icon's middle, along
/// the bar.
pub fn hangs_at(items: &[Item], part: Part, at: ScreenEdge) -> Option<u32> {
    items.iter().find_map(|it| match it {
        Item::Panel { rect, tag: Some(Target::Open(p)), .. } if *p == part => Some(if at.upright() { rect.y + rect.h / 2 } else { rect.x + rect.w / 2 }),
        _ => None,
    })
}

pub(super) fn percent(v: f32) -> String {
    format!("{}%", (v * 100.0).round() as u32)
}

pub(super) fn panel(rect: Rect, color: Option<[u8; 4]>, radius: f32, tag: Option<Target>) -> Item {
    let mut style = Style::default().radius(radius);
    style.bg = color;
    Item::Panel { rect, style, tag }
}

#[cfg(test)]
#[path = "status_tests.rs"]
mod tests;
