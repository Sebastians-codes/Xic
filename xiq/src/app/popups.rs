//! The popups that hang from the bar's icons: which one shows, under which
//! icon, and what keeps it there. There is one panel for all of them
//! (`Kind::Sys`), as only one shows at a time; it glides to where the next one
//! hangs. What they show is `bar::syspanel`, what they do `app::sys`.
//!
//! One opens under the pointer and closes once that is gone. A click on its
//! icon pins it: it stays, wherever the pointer goes, until another click
//! there or Escape. What is typed or asked in one holds it too.

use super::*;
use crate::bar::nowplaying::Geom;
use crate::bar::parts::{Part, Popup};
use crate::bar::syspanel;

/// How long the panel takes from one icon to the next.
const GLIDE_S: f32 = 0.22;

/// Which part of the keyboard a panel is to have.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keys {
    #[default]
    None,
    /// As a window: one works beside it.
    Beside,
    /// All of it: something is typed into it.
    All,
}

pub struct Popups {
    /// The icon whose popup the panel shows, or showed last.
    from: Part,
    pinned: bool,
    /// It was closed under the pointer, which opens it again once it was
    /// somewhere else.
    shut: bool,
    /// A window over a whole screen had the focus.
    covered: bool,
    /// Where the panel's body starts on the screen.
    left: crate::ui::anim::Tween,
    /// How far each icon is lit.
    lit: [crate::ui::anim::Tween; Part::ALL.len()],
}

impl Default for Popups {
    fn default() -> Self {
        Self {
            from: Part::System,
            pinned: false,
            shut: false,
            covered: false,
            left: crate::ui::anim::Tween::out_cubic(0.0, GLIDE_S),
            lit: Part::ALL.map(|_| crate::ui::anim::Tween::out_cubic(0.0, N::FADE_S)),
        }
    }
}

impl Popups {
    pub fn shown(&self) -> Popup {
        self.from.popup().unwrap_or(Popup::System)
    }

    pub fn from(&self) -> Part {
        self.from
    }

    pub fn pinned(&self) -> Option<Part> {
        self.pinned.then_some(self.from)
    }

    pub fn lit(&self) -> [f32; Part::ALL.len()] {
        self.lit.each_ref().map(|t| t.value())
    }

    pub fn is_active(&self) -> bool {
        self.left.is_active() || self.lit.iter().any(|t| t.is_active())
    }
}

impl AppState {
    /// The icon in the open bar that the pointer is on.
    pub(super) fn popup_hover(&self) -> Option<Part> {
        self.icon_hover().filter(|part| part.popup().is_some())
    }

    /// The icon under the pointer that something opens from.
    fn icon_hover(&self) -> Option<Part> {
        let p = self.pointer.filter(|p| p.kind == Kind::Bar && p.out == self.active_out)?;
        if self.reveal_of(p.out) < 0.99 {
            return None;
        }
        match self.hit_at()?.target {
            Target::Open(part) => Some(part),
            Target::Launcher => Some(Part::Launcher),
            Target::Pulse => Some(Part::Pulse),
            _ => None,
        }
    }

    /// Whether that popup is open, or opening.
    pub(super) fn popup_open(&self, popup: Popup) -> bool {
        self.sys_ext.target() > 0.0 && self.popups.shown() == popup
    }

    /// Whether it stays wherever the pointer is.
    pub(super) fn popup_held(&self) -> bool {
        self.popups.pinned || self.password_holds() || self.pairing_holds() || self.eq.editing()
    }

    /// Whether the pointer opens a popup, or keeps the one that shows; on an
    /// icon of another one it goes over to that.
    pub(super) fn popup_wanted(&mut self) -> bool {
        let over = self.popup_hover();
        let on_panel = self.hover[Kind::Sys.code()];
        if over.is_none() && !on_panel || over.is_some_and(|part| part.popup() != self.popups.from.popup()) {
            self.popups.shut = false;
        }
        if self.popups.shut {
            return false;
        }
        match over {
            Some(part) if part != self.popups.from => {
                let free = !self.popup_held();
                if free {
                    self.show_popup(part);
                }
                free
            }
            _ => over.is_some() || on_panel,
        }
    }

    /// The panel is to show the popup of `part` from now on.
    pub(super) fn show_popup(&mut self, part: Part) {
        let was = self.popups.shown();
        self.popups.from = part;
        if self.popups.shown() != was {
            // What was asked in the other one is out of sight.
            self.net_page = 0;
            self.password_left(true);
            self.stop_search();
            self.eq_done();
            self.look_at_battery();
            self.dirty_drop(Kind::Sys);
        }
        self.dirty();
    }

    /// A click on an icon: its popup stays, or goes if it did.
    pub(super) fn popup_press(&mut self, part: Part) {
        if self.popups.pinned && self.popups.shown() == part.popup().unwrap_or(Popup::System) {
            return self.close_popup();
        }
        self.show_popup(part);
        self.popups.pinned = true;
        self.popups.shut = false;
        self.update_open();
        self.dirty();
        self.dirty_drop(Kind::Sys);
    }

    /// The popup goes, also from under the pointer.
    pub(super) fn close_popup(&mut self) {
        self.unpin_popup();
        self.popups.shut = true;
        (self.sys_hold_until, self.sys_src_was) = (None, false);
        self.power_sure = None;
        self.password_left(true);
        self.stop_search();
        self.update_open();
        self.dirty();
    }

    /// It stays only as long as the pointer keeps it.
    pub(super) fn unpin_popup(&mut self) {
        self.eq_done();
        if std::mem::take(&mut self.popups.pinned) {
            self.dirty();
            self.dirty_drop(Kind::Sys);
        }
    }

    /// Whether another panel would lie on the popup that is held open.
    pub(super) fn popup_in_the_way(&self, of: Kind) -> bool {
        let Some(o) = self.outs.get(self.active_out).filter(|_| self.popup_held() && self.sys_ext.target() > 0.0) else { return false };
        let along = |g: Geom| if o.bar_edge.vertical() { (g.top, g.top + g.h as i32) } else { (g.margin_left, g.margin_left + g.w as i32) };
        let span = |kind: Kind| o.drop(kind).geom.map(along);
        let (Some(a), Some(b)) = (span(Kind::Sys), span(of)) else { return false };
        a.0 < b.1 && b.0 < a.1
    }

    /// Which part of the keyboard the panel is to have.
    pub(super) fn popup_keys(&self) -> Keys {
        if self.sys_wants_keys() {
            Keys::All
        } else if (self.popups.pinned || self.eq.editing()) && self.sys_ext.target() > 0.0 {
            Keys::Beside
        } else {
            Keys::None
        }
    }

    /// Hangs the panel under the middle of its icon, or beside it, within
    /// `room`, both on the screen; where the icon is not on the bar, at the
    /// room's end.
    pub(super) fn place_popup(&mut self, i: usize, middle: Option<i32>, room: (i32, i32), qh: &QueueHandle<AppState>) {
        if i != self.active_out || self.sys_body.target() <= 0.0 {
            // What is still drawn on a monitor that was left goes from there.
            if let Some(g) = self.outs[i].drop(Kind::Sys).geom.filter(|_| self.outs[i].drop(Kind::Sys).drawn_h.is_some()) {
                self.place_drop(i, Kind::Sys, g, qh);
            }
            return;
        }
        let (upright, middle) = (self.outs[i].bar_edge.vertical(), middle.unwrap_or(room.1));
        let high = self.sys_body.target() as i32;
        let left = if upright { (middle - high / 2).clamp(room.0, (room.1 - high).max(room.0)) } else { syspanel::left_of(middle, room) } as f32;
        if self.sys_ext.value() < 0.001 {
            self.popups.left.set(left);
        } else {
            self.popups.left.to(left);
        }
        let left = self.popups.left.value().round() as i32;
        let surf_h = self.sys_surf_h();
        let g = if upright { syspanel::geom_span(0, syspanel::BODY_W, surf_h).map(|g| Geom { top: left, ..g }) } else { syspanel::geom(left, room, surf_h) };
        if let Some(g) = g {
            self.place_drop(i, Kind::Sys, g, qh);
        }
    }

    /// Per frame: the icons light up, and the panel glides.
    pub(super) fn step_popups(&mut self, dt: f32) -> bool {
        // One that stays would be on top of the game that just began.
        let covered = self.model.comp.fullscreen;
        if covered && !std::mem::replace(&mut self.popups.covered, covered) {
            self.unpin_popup();
        }
        let over = self.icon_hover();
        let open = (self.sys_ext.target() > 0.0).then_some(self.popups.from);
        let launcher = (self.launcher.open && self.l_out == Some(self.active_out)).then_some(Part::Launcher);
        let mut moved = self.popups.left.step(dt);
        if moved {
            self.dirty_drop(Kind::Sys);
        }
        for (part, lit) in Part::ALL.into_iter().zip(&mut self.popups.lit) {
            lit.to([over, open, launcher].contains(&Some(part)) as u8 as f32);
            moved |= lit.step(dt);
        }
        moved
    }
}

#[cfg(test)]
#[path = "popups_tests.rs"]
mod tests;
