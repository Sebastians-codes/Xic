//! The tabs, and what the timeline is worked with. Pure.

use super::view::{clock, fine_clock, title, Page};
use super::*;
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Clips,
    /// The open one on its timeline.
    Edit,
    /// Under the gear: about no clip.
    Recorder,
}

pub const TABS: [Tab; 3] = [Tab::Clips, Tab::Edit, Tab::Recorder];

impl Tab {
    fn place(self) -> usize {
        TABS.iter().position(|t| *t == self).unwrap_or(0)
    }

    /// What shows it.
    pub fn act(self) -> Act {
        Act::Tab(self.place() as u8)
    }

    /// A clip is edited there, on its timeline.
    pub fn edits(self) -> bool {
        self == Tab::Edit
    }

    /// The one `by` further, round and round.
    pub fn next(self, by: isize) -> Tab {
        TABS[(self.place() as isize + by).rem_euclid(TABS.len() as isize) as usize]
    }

    fn label(self, p: &Panel) -> String {
        match self {
            Tab::Clips if p.clips.iter().filter(|c| !c.project).nth(1).is_some() => format!("Clips  {}", p.clips.iter().filter(|c| !c.project).count()),
            Tab::Clips => "Clips".into(),
            Tab::Edit => "Edit".into(),
            Tab::Recorder => "Settings".into(),
        }
    }
}

/// The names side by side, and that of the clip that is edited; the gear at
/// the end, and before it what takes changes back.
pub fn bar(page: &mut Page, p: &Panel, r: Rect) {
    let mut x = r.x;
    for tab in TABS.into_iter().filter(|t| *t != Tab::Recorder) {
        let label = tab.label(p);
        let w = page.fonts.measure(Family::Sans, &label, 14.0, 0.0) + 34;
        let at = Rect::new(x, r.y, w, r.h);
        x += w + 6;
        let act = tab.act();
        let on = tab == p.tab;
        if on || page.over(act) {
            page.panel(at, if on { N::press_tint() } else { N::hover_tint() }, r.h as f32 / 2.0);
        }
        page.text(at, &label, if on || page.over(act) { N::fg() } else { N::dim() }, 14.0, HAlign::Center);
        page.hit(at, at, act);
    }
    let gear = Rect::new(r.right() - r.h, r.y, r.h, r.h);
    let act = Tab::Recorder.act();
    let on = p.tab == Tab::Recorder;
    if on || page.over(act) {
        page.panel(gear, if on { N::press_tint() } else { N::hover_tint() }, r.h as f32 / 2.0);
    }
    let color = if on || page.over(act) { N::fg() } else { N::dim() };
    page.items.push(Item::Icon { rect: Rect::new(gear.x + 8, gear.y + 8, 16, 16), icon: Icon::Gear, color });
    page.hit(gear, gear, act);
    let keys = Rect { x: gear.x - 4 - r.h, ..gear };
    let on = p.keys || page.over(Act::Keys);
    if on {
        page.panel(keys, if p.keys { N::press_tint() } else { N::hover_tint() }, r.h as f32 / 2.0);
    }
    page.text(keys, "?", if on { N::fg() } else { N::dim() }, 16.0, HAlign::Center);
    page.hit(keys, keys, Act::Keys);
    if !p.tab.edits() || p.clips.is_empty() || p.keys {
        return;
    }
    let mut end = keys.x - 8;
    let edited = p.source().is_some_and(|of| !p.edit(&of).is_none(&of));
    for (label, w, act, can) in [("Start over", 92, Act::Reset, edited), ("Redo", 64, Act::Redo, p.can_undo(false)), ("Undo", 64, Act::Undo, p.can_undo(true))] {
        end -= w + 6;
        let at = Rect::new(end, r.y + 2, w, r.h - 4);
        match can {
            true => page.button(at, label, act, false),
            false => page.text(at, label, N::dot(), 12.0, HAlign::Center),
        }
    }
    let name = Rect::new(x + 14, r.y + 2, (end - 14).saturating_sub(x + 14), r.h - 4);
    named(page, p, name);
}

/// What the clip that is edited is called; a press changes that.
fn named(page: &mut Page, p: &Panel, r: Rect) {
    let Some(path) = p.path() else { return };
    let (name, when) = title(path);
    let shown = p.naming.as_ref().map_or(name, |n| format!("{n}\u{2502}"));
    let w = (page.fonts.measure(Family::Sans, &shown, 14.0, 0.0) + 24).clamp(60, r.w.max(60));
    let at = Rect { w, ..r };
    if p.naming.is_some() || page.over(Act::Rename) {
        page.panel(at, if p.naming.is_some() { N::field_tint() } else { N::hover_tint() }, 8.0);
    }
    page.text(Rect::new(at.x + 10, at.y, at.w - 14, at.h), &shown, N::fg(), 14.0, HAlign::Left);
    page.hit(at, at, Act::Rename);
    let rest = Rect::new(at.right() + 4, r.y, r.right().saturating_sub(at.right() + 4), r.h);
    if rest.w > 80 {
        page.text(rest, &when.unwrap_or_default(), N::dim(), 12.0, HAlign::Left);
    }
}

/// Playing, the time, and exact places on the clip.
pub fn tools(page: &mut Page, p: &Panel, r: Rect) {
    let Some(of) = p.source() else { return };
    let mut x = r.x;
    let mut place = |w: u32| {
        x += w + 8;
        Rect::new(x - w - 8, r.y, w, r.h)
    };
    page.button(place(40), "\u{2039}", Act::Step(false), false);
    page.button(place(76), if p.playing { "Pause" } else { "Play" }, Act::Player, true);
    page.button(place(40), "\u{203a}", Act::Step(true), false);
    let _ = place(4);
    let now = if p.roll.part().is_some() { fine_clock(p.at) } else { clock(p.at) };
    page.text(place(130), &format!("{now} / {}", clock(of.length)), N::fg(), 13.0, HAlign::Left);
    if !p.large {
        let split = p.edit(&of).split_at(p.looked_at()).is_some();
        page.button(place(60), if split { "Join" } else { "Split" }, Act::Split, false);
        page.button(place(86), "Start here", Act::StartHere, false);
        page.button(place(80), "End here", Act::EndHere, false);
    }
    let mut right = r.right() + 8;
    let mut place = |w: u32| {
        right -= w + 8;
        Rect::new(right, r.y, w, r.h)
    };
    page.button(place(36), "+", Act::Zoom(true), false);
    closeness(page, p, &of, place(84));
    page.button(place(36), "\u{2212}", Act::Zoom(false), false);
    let label = place(52);
    match p.roll.is_all() {
        true => page.text(label, "Zoom", N::dim(), 13.0, HAlign::Center),
        false => page.button(label, "All", Act::All, false),
    }
}

/// How close the strip is, to be pulled.
fn closeness(page: &mut Page, p: &Panel, of: &Source, r: Rect) {
    let track = Rect::new(r.x + 6, r.y, r.w - 12, r.h);
    let (x, mid) = (track.x as f32, r.y as f32 + r.h as f32 / 2.0);
    let far = p.shown(of).closeness(of.length) as f32 * track.w as f32;
    page.items.push(Item::Pill { x, y: mid - 2.0, w: track.w as f32, h: 4.0, color: N::track() });
    page.items.push(Item::Pill { x, y: mid - 2.0, w: far.max(4.0), h: 4.0, color: N::accent() });
    let d = if page.over(Act::Closer) { 14.0 } else { 12.0 };
    page.items.push(Item::Pill { x: x + far - d / 2.0, y: mid - d / 2.0, w: d, h: d, color: N::fg() });
    page.hit(r, track, Act::Closer);
}
