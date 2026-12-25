//! Menus coming and going: one unrolls from where it was opened as it fades
//! in, and rolls back up into it as it fades out. A closed one is a picture
//! only, of what it last showed: clicks go through it.

use super::menu::Menu;
use super::*;
use crate::ui::anim::Tween;
use crate::ui::scene::Item;

const IN_S: f32 = 0.22;
const OUT_S: f32 = 0.2;
/// The part of its height a menu starts with, and ends at.
const LEAST: f32 = 0.3;
const RADIUS: f32 = 12.0;

/// What a menu shows, all of it, on output `out`: its card and the rows on it.
#[derive(Clone)]
pub(super) struct Shown {
    pub out: usize,
    pub items: Vec<Item>,
    pub card: Rect,
    /// How far down the card it was opened from.
    pub out_of: u32,
}

pub(super) struct Folds {
    /// How far the open menu has come.
    come: Tween,
    shown: Option<Shown>,
    /// The one on its way out, and how much of it is left.
    going: Option<(Shown, Tween)>,
}

impl Default for Folds {
    fn default() -> Self {
        Folds { come: Tween::out_cubic(1.0, IN_S), shown: None, going: None }
    }
}

impl Folds {
    pub fn active(&self) -> bool {
        self.come.is_active() || self.going.is_some()
    }

    /// The open menu goes from as far as it had come.
    fn close(&mut self) {
        let Some(shown) = self.shown.take() else { return };
        let mut left = Tween::out_cubic(self.come.value(), OUT_S);
        left.to(0.0);
        self.going = Some((shown, left));
    }

    /// Another opens on output `out`, in place of one still going there.
    fn open(&mut self, out: usize) {
        self.going.take_if(|(shown, _)| shown.out == out);
        self.shown = None;
        self.come.set(0.0);
        self.come.to(1.0);
    }
}

/// How far down a menu of height `h` with its top at `y` the point `at` is.
pub(super) fn from(at: i32, y: i32, h: u32) -> u32 {
    (at - y).clamp(0, h as i32) as u32
}

/// The top and the height of a card of which `much` (0 to 1) is unrolled.
fn rolled(card: Rect, out_of: u32, much: f32) -> (f32, f32) {
    let away = (1.0 - LEAST) * (1.0 - much.clamp(0.0, 1.0));
    (card.y as f32 + out_of as f32 * away, card.h as f32 * (1.0 - away))
}

impl AppState {
    /// `menu` is up, in place of any other.
    pub(super) fn show_menu(&mut self, menu: Menu) {
        self.close_menu();
        self.folds.open(menu.out);
        let d = self.outs[menu.out].drop_mut(Kind::Menu);
        d.pos = None; // re-send its size (menus differ)
        d.surf.change = Change::Full;
        self.menu = Some(menu);
        self.update_open();
    }

    pub(super) fn close_menu(&mut self) {
        if let Some(m) = self.menu.take() {
            // (One still going elsewhere is gone.)
            let other = self.folds.going.as_ref().map(|(shown, _)| shown.out);
            self.folds.close();
            for out in other.into_iter().chain([m.out]) {
                if let Some(o) = self.outs.get_mut(out) {
                    o.drop_mut(Kind::Menu).surf.change = Change::Full;
                }
            }
        }
    }

    /// Whether the open menu is on the screen: one that is yet to come has no
    /// pointer to lose.
    pub(super) fn menu_up(&self) -> bool {
        let out = self.menu.and_then(|m| self.outs.get(m.out));
        out.is_some_and(|o| o.drop(Kind::Menu).drawn_h.is_some())
    }

    /// Per frame: menus unroll and roll up.
    pub(super) fn step_menu(&mut self, dt: f32) -> bool {
        let come = self.folds.come.is_active();
        self.folds.come.step(dt);
        let left = self.folds.going.as_mut().map(|(shown, left)| {
            left.step(dt);
            shown.out
        });
        let up = self.menu.filter(|_| come).map(|m| m.out);
        for out in up.into_iter().chain(left) {
            if let Some(o) = self.outs.get_mut(out) {
                o.drop_mut(Kind::Menu).surf.change = Change::Full;
            }
        }
        come || left.is_some()
    }

    /// Draws the open menu, which shows `shown` now.
    pub(super) fn menu_open(&mut self, shown: Shown, qh: &QueueHandle<AppState>) {
        self.present_menu(&shown, self.folds.come.value(), true, qh);
        self.folds.shown = Some(shown);
    }

    /// Draws what is left of a closed menu on output `i`; false once nothing
    /// is.
    pub(super) fn menu_going(&mut self, i: usize, qh: &QueueHandle<AppState>) -> bool {
        let Some((shown, left)) = self.folds.going.take_if(|(shown, _)| shown.out == i) else { return false };
        // (Without the compositor's fading it would end as a stub.)
        if !left.is_active() || self.fade_mgr.is_none() || self.outs[i].drop(Kind::Menu).drawn_h.is_none() {
            return false;
        }
        self.present_menu(&shown, left.value(), false, qh);
        self.folds.going = Some((shown, left));
        true
    }

    /// Puts a menu on the screen, `much` of it there.
    fn present_menu(&mut self, shown: &Shown, much: f32, takes_input: bool, qh: &QueueHandle<AppState>) {
        let (blur, frosted) = (self.blur(), AppState::frost_theme());
        let AppState { fonts, outs, shm, comp, fade_mgr, .. } = self;
        let (Some(fonts), Some(shm), Some(comp)) = (fonts.as_ref(), shm.as_ref(), comp.as_ref()) else { return };
        let id = sid(shown.out, Kind::Menu);
        let d = outs[shown.out].drop_mut(Kind::Menu);
        let card = shown.card;
        let (top, tall) = rolled(card, shown.out_of, much);
        let mut items = shown.items.clone();
        if let Some(Item::Panel { style, .. }) = items.first() {
            let color = style.bg.unwrap_or_default();
            items[0] = Item::Card { x: card.x as f32, y: top, w: card.w as f32, h: tall, fillet: 0.0, top_radius: RADIUS, radius: RADIUS, color };
        }
        let (from, to) = (top.floor() as u32, (top + tall).ceil() as u32);
        let unrolled = Rect::new(card.x, from, card.w, to - from);
        let input = match takes_input {
            true => vec![[card.x as i32, card.y as i32, card.w as i32, card.h as i32]],
            false => Vec::new(),
        };
        let veiled = d.surf.veil(fade_mgr.as_ref(), qh, much);
        let changed = crate::ui::scene::damage(&d.surf.prev_items, &items, fonts);
        if changed.is_none() && d.drawn_h.is_some() {
            match veiled {
                true => d.surf.recommit(qh, id),
                false => d.surf.change = Change::Nothing,
            }
            return;
        }
        let r = [unrolled.x as i32, unrolled.y as i32, unrolled.w as i32, unrolled.h as i32];
        let frost = frosted.then(|| rounded_rects(r[0], r[1], r[2], r[3], RADIUS + 1.0, RADIUS + 1.0));
        d.surf.set_blur(blur.as_ref(), comp, qh, frost);
        // The theme's outline / shadow / glass rim, like the rest of xiq.
        let deco = N::chrome_deco();
        let mut dc = d.surf.deco.take_out();
        let committed = d.surf.present(shm, comp, qh, id, input, changed, |b, clip| {
            b.clipped(clip).fill(0);
            dc.under(&mut b.clipped(clip), &items[..1.min(items.len())], deco, crate::ui::render::deco::Open::NONE, fonts);
            let r = crate::ui::scene::CpuRenderer::new(fonts);
            r.render(&items[..1.min(items.len())], &mut b.clipped(clip));
            r.render(&items[1.min(items.len())..], &mut b.clipped(clip).clipped(unrolled));
            dc.over(&mut b.clipped(clip), deco);
        });
        d.surf.deco = dc;
        if committed {
            d.drawn_h = Some(card.h);
            d.surf.prev_items = items;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::W;

    const CARD: Rect = Rect { x: 20, y: 30, w: 200, h: 400 };

    #[test]
    fn a_menu_unrolls_from_the_point_it_was_opened_at() {
        // At its top, at its bottom, and in between.
        for (out_of, still) in [(0, 30.0), (400, 430.0), (100, 130.0)] {
            let (mut above, mut below) = (still, still);
            for step in 0..=10 {
                let (top, tall) = rolled(CARD, out_of, step as f32 / 10.0);
                assert!(top <= above + 0.01 && top + tall >= below - 0.01, "it only grows");
                assert!(top <= still + 0.01 && top + tall >= still - 0.01, "{out_of}: around that point");
                (above, below) = (top, top + tall);
            }
            assert_eq!(rolled(CARD, out_of, 1.0), (30.0, 400.0));
        }
        assert_eq!((from(5, 30, 400), from(130, 30, 400), from(900, 30, 400)), (0, 100, 400));
    }

    fn app() -> AppState {
        let mut app = AppState { runner: None, ..Default::default() };
        let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        std::mem::forget(peer);
        let backend = wayland_client::backend::Backend::connect(sock).unwrap();
        for _ in 0..2 {
            app.outs.push(Out::new(<wayland_client::protocol::wl_output::WlOutput as wayland_client::Proxy>::inert(backend.downgrade())));
        }
        app
    }

    fn menu(out: usize) -> Menu {
        Menu { widget: Kind::W(W::Clock), tray: false, picker: false, out, x: 0, y: 0, out_of: 0 }
    }

    fn shown(out: usize) -> Shown {
        Shown { out, items: Vec::new(), card: CARD, out_of: 0 }
    }

    /// Steps until nothing moves, as often as the screen refreshes.
    fn settle(app: &mut AppState) -> usize {
        let steps = (0..400).take_while(|_| {
            app.step_menu(1.0 / 165.0);
            app.folds.active() && app.folds.going.as_ref().is_none_or(|(_, left)| left.is_active())
        });
        steps.count()
    }

    #[test]
    fn a_menu_comes_at_once_and_a_closed_one_goes_from_as_far_as_it_came() {
        let mut app = app();
        app.show_menu(menu(0));
        assert!(app.folds.active() && !app.menu_up());
        app.folds.shown = Some(shown(0));
        app.step_menu(0.05);
        let come = app.folds.come.value();
        assert!(come > 0.2 && come < 1.0, "{come}");
        app.close_menu();
        assert!(app.menu.is_none());
        let left = app.folds.going.as_ref().unwrap().1.value();
        assert_eq!(left, come);
        let took = settle(&mut app);
        assert!((10..40).contains(&took), "{took}");
    }

    #[test]
    fn one_opened_in_its_place_ends_it_and_one_elsewhere_does_not() {
        let mut app = app();
        for (out, goes_on) in [(0, false), (1, true)] {
            app.show_menu(menu(0));
            app.folds.shown = Some(shown(0));
            settle(&mut app);
            app.show_menu(menu(out));
            assert_eq!(app.folds.going.is_some(), goes_on, "{out}");
            assert!(app.folds.shown.is_none());
        }
    }

    #[test]
    fn one_closed_before_it_was_drawn_leaves_nothing_to_go() {
        let mut app = app();
        app.show_menu(menu(0));
        app.close_menu();
        assert!(app.folds.going.is_none());
    }
}
