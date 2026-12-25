//! Popups as they come and go: each grows out of the point it was opened from
//! and goes back into it as it closes, while windows animate. Only a picture
//! of it goes: for its client and the pointer it is closed at once.

use std::time::Duration;

use layout::Point;

use super::paint::{append, window};
use super::{Client, ClientId, Cx, Fault, Server, WindowRef};
use crate::config;
use crate::desktop::fades::eased;
use crate::render::scene::{Element, fade_about, shift};
use crate::shell::{Kind, Parent, XdgId};

/// How long popups take to come and go.
#[derive(Debug, Default)]
pub struct PopupFades {
    /// Zero: they do so at once.
    pub duration: Duration,
    /// The last of those under way is done by then.
    until: Duration,
}

/// Where a popup that closed was, and how it goes.
#[derive(Debug, Clone, Copy)]
pub(super) struct Going {
    parent: Parent,
    /// In the parent's window geometry.
    place: (i32, i32),
    /// The point in it that it goes back into.
    into: (i32, i32),
    /// How much of it showed as it closed.
    from: f32,
    since: Duration,
}

fn plus(a: (i32, i32), b: (i32, i32)) -> (i32, i32) {
    (a.0.saturating_add(b.0), a.1.saturating_add(b.1))
}

/// Draws a popup with its corner at `at` as it is when `shown` (0 to 1) of it
/// shows: smaller about the point `out_of` in it, and see-through.
fn grown(elements: &mut [Element], at: (i32, i32), out_of: (i32, i32), shown: f32) {
    let shown = shown.clamp(0.0, 1.0);
    let scale = config::POPUP_SMALLEST + (1.0 - config::POPUP_SMALLEST) * shown;
    let about = plus(at, out_of);
    fade_about(elements, (about.0 as f32, about.1 as f32), (scale, shown));
}

impl Cx<'_> {
    /// A popup mapped: from now on it grows. What was kept of one that showed
    /// in the same surface goes.
    pub fn popup_opened(&mut self, xdg: XdgId) -> Result<(), Fault> {
        self.forget_window(xdg)?;
        let (now, fades) = (self.shared.now, &mut self.shared.popup_fades);
        let since = (!fades.duration.is_zero()).then_some(now);
        if let Some(Kind::Popup(p)) = self.resources.shell.get_mut(xdg).map(|x| &mut x.kind) {
            p.since = since;
            fades.until = now.saturating_add(fades.duration);
        }
        Ok(())
    }

    /// A popup that is mapped closes: what it shows is kept to go.
    pub fn keep_popup(&mut self, xdg: XdgId) {
        let (now, fades) = (self.shared.now, &mut self.shared.popup_fades);
        let found = self.resources.shell.get(xdg).filter(|x| x.mapped);
        let Some(Kind::Popup(p)) = found.map(|x| &x.kind) else {
            return;
        };
        if fades.duration.is_zero() {
            return;
        }
        let going = Going {
            parent: p.parent,
            place: (p.place.x, p.place.y),
            into: p.out_of,
            from: p.since.map_or(1.0, |s| eased(s, fades.duration, now)),
            since: now,
        };
        fades.until = now.saturating_add(fades.duration);
        self.keep(xdg, Some(going));
    }
}

impl Server {
    /// Appends the popups on something whose corner is at `corner`, and
    /// theirs, each over what opened it.
    pub(super) fn compose_popups(
        &self,
        id: ClientId,
        client: &Client,
        parent: Parent,
        corner: (i32, i32),
        out: &mut Vec<Element>,
    ) {
        let resources = &client.resources;
        let (now, fade) = (self.shared.now, self.shared.popup_fades.duration);
        let blur = self.offers_blur();
        for (xdg, x) in resources.shell.iter() {
            let Kind::Popup(popup) = &x.kind else {
                continue;
            };
            if popup.parent != parent || !x.mapped {
                continue;
            }
            let at = plus(corner, (popup.place.x, popup.place.y));
            let from = out.len();
            window(resources, xdg, at, &mut |surface, state, origin| {
                append(resources, (id, surface, state), origin, None, blur, out);
            });
            if let Some(since) = popup.since {
                let shown = eased(since, fade, now);
                grown(&mut out[from..], at, popup.out_of, shown);
            }
            self.compose_popups(id, client, Parent::Xdg(xdg), at, out);
        }
        self.compose_going(id, client, parent, corner, out);
    }

    /// The same of the popups that closed.
    fn compose_going(
        &self,
        id: ClientId,
        client: &Client,
        parent: Parent,
        corner: (i32, i32),
        out: &mut Vec<Element>,
    ) {
        let (now, fade) = (self.shared.now, self.shared.popup_fades.duration);
        for (window, going, elements) in self.shared.remains.going() {
            if window.client != id || going.parent != parent {
                continue;
            }
            let at = plus(corner, going.place);
            let from = out.len();
            out.extend(elements);
            let (x, y) = (at.0.saturating_neg(), at.1.saturating_neg());
            shift(&mut out[from..], Point { x, y });
            let shown = going.from * (1.0 - eased(going.since, fade, now));
            grown(&mut out[from..], at, going.into, shown);
            // What it had opened closed with it.
            self.compose_popups(id, client, Parent::Xdg(window.xdg), at, out);
        }
    }

    /// Lets go of the popups that have gone from sight.
    pub fn settle_popups(&mut self) {
        let (now, fade) = (self.shared.now, self.shared.popup_fades.duration);
        let over = |g: &Going| now.saturating_sub(g.since) >= fade;
        let gone = |server: &Server| -> Option<WindowRef> {
            let mut going = server.shared.remains.going();
            going.find(|(_, g, _)| over(g)).map(|(window, ..)| window)
        };
        while let Some(window) = gone(self) {
            self.forget(window);
        }
    }

    /// Whether a popup is on its way in or out, so that frames are needed.
    pub fn popups_moving(&self) -> bool {
        self.shared.now < self.shared.popup_fades.until
    }
}

impl crate::shell::Positioner {
    /// The point in a popup placed there that is nearest to what it was
    /// opened from: it grows out of that.
    pub fn out_of(&self, place: crate::surface::Rect) -> (i32, i32) {
        let on = self.anchor_rect.unwrap_or(place);
        let nearest = |from: i32, length: i32, start: i32, room: i32| {
            let middle = i64::from(from) + i64::from(length / 2) - i64::from(start);
            middle.clamp(0, room.max(0).into()) as i32
        };
        (
            nearest(on.x, on.width, place.x, place.width),
            nearest(on.y, on.height, place.y, place.height),
        )
    }
}

#[cfg(test)]
mod tests {
    use layout::Rect;

    use super::*;
    use crate::shell::Positioner;
    use crate::surface::Rect as Area;

    #[test]
    fn a_popup_grows_out_of_what_it_was_opened_from() {
        let from = |anchor, place| {
            let positioner = Positioner {
                anchor_rect: Some(anchor),
                ..Positioner::default()
            };
            positioner.out_of(place)
        };
        // Under a button: from the middle of the button, at its upper edge.
        let button = Area::new(100, 10, 40, 20);
        assert_eq!(from(button, Area::new(100, 30, 200, 300)), (20, 0));
        // Over it, having had no room below.
        assert_eq!(from(button, Area::new(100, -290, 200, 300)), (20, 300));
        // At the pointer, its corner there.
        let pointer = Area::new(50, 60, 1, 1);
        assert_eq!(from(pointer, Area::new(50, 60, 80, 90)), (0, 0));
        // Pushed back onto the screen, the pointer is somewhere in it.
        assert_eq!(from(pointer, Area::new(20, 0, 80, 90)), (30, 60));
    }

    #[test]
    fn a_popup_shows_whole_and_unmoved_once_it_has_come() {
        let element = Element::new(
            crate::render::scene::Content::Fill,
            Rect::new(10, 20, 30, 40),
            0,
        );
        let mut elements = [element];
        grown(&mut elements, (10, 20), (0, 0), 1.0);
        assert_eq!(elements, [element]);
        grown(&mut elements, (10, 20), (0, 0), 0.5);
        let [half] = elements;
        assert_eq!(half.rect.loc, element.rect.loc, "it grows from there");
        assert!(half.rect.size.w < 30 && half.rect.size.h < 40, "{half:?}");
        assert_eq!(half.opacity, 0.5);
    }
}
