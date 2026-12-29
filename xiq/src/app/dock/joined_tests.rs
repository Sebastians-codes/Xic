use super::super::look::{DockLook, Icons, Plan};
use super::super::size::Size;
use super::*;
use crate::bar::full::CURVE;
use crate::config::border::Line;
use crate::config::Look;
use crate::ui::render::deco::{Cache, Deco};
use crate::ui::render::fb::{Buf, Framebuf};
use crate::ui::render::font::{FontSet, Painter};
use crate::ui::scene::CpuRenderer;

const GREY: N::Rgba = [40, 40, 40, 255];
const PINK: N::Rgba = [255, 150, 150, 255];
const BAR: u32 = 36;
/// How much lighter or darker the soft inner rim of a line may be: how deep in
/// it a pixel lies is counted in sixteenths. (And in a pixel or two more, by
/// which side of it the line is followed from.)
const RIM: u32 = 32;

fn fonts() -> FontSet {
    let p = |l: &[&str]| l.iter().find_map(|p| Painter::new(p).ok()).unwrap();
    FontSet::new(p(&N::MONO_FONTS), p(&N::SANS_FONTS))
}

fn deco(width: f32, shadow: bool) -> Deco {
    Deco { line: (width > 0.0).then_some(Line { from: PINK, to: PINK, width }), shadow, sheen: false }
}

/// A screen of so many pixels with a bar and a dock.
#[derive(Clone, Copy, Debug)]
struct Desk {
    screen: (u32, u32),
    scale: f32,
    bar: Edge,
    /// How far the bar's ends curve.
    curve: u32,
    /// How many layout px of it have slid away, if it does that at all.
    away: Option<u32>,
    dock: Edge,
    look: DockLook,
    ext: f32,
    deco: Deco,
}

impl Desk {
    fn new(bar: Edge, dock: Edge, look: DockLook) -> Self {
        Desk { screen: (700, 500), scale: 1.0, bar, curve: CURVE, away: None, dock, look, ext: 1.0, deco: deco(3.0, false) }
    }

    fn up(&self, v: u32) -> u32 {
        up(v, self.scale)
    }

    fn bar_at(&self) -> BarAt {
        let deep = self.up(BAR + CURVE + 60);
        let surface = if self.bar.vertical() { (deep, self.screen.1) } else { (self.screen.0, deep) };
        BarAt { edge: self.bar, surface, deep: self.up(BAR), away: self.up(self.away.unwrap_or(0)), scale: self.scale }
    }

    /// The dock, its surface's size and where that begins on the screen.
    fn dock(&self) -> (Plan, (u32, u32), (i32, i32)) {
        let shows = self.up(BAR) as f32 - self.bar_at().away as f32;
        let (over, most) = if self.away.is_some() { (shows / self.scale, BAR) } else { (0.0, 0) };
        let beside = Beside { edge: self.bar, over, most, one: Some(self.curve) };
        let kept = if self.away.is_some() { 0 } else { self.up(BAR) };
        let whole = if self.dock.vertical() { self.screen.1 } else { self.screen.0 };
        let whole = whole - if self.bar == self.dock { 0 } else { kept };
        let plan = Plan::new(self.look, Size::default(), self.dock, Icons::from(3), (whole as f32 / self.scale).round() as u32, 28).with(Some(beside));
        let (w, h) = plan.surface();
        let size = match (plan.stretches(), self.dock.vertical()) {
            (false, _) => (self.up(w), self.up(h)),
            (_, true) => (self.up(w), whole),
            (_, false) => (whole, self.up(h)),
        };
        let plan = plan.on(Some(size), self.scale);
        // (Between where the bar is and the other end, or in the middle.)
        let (sw, sh, w, h) = (self.screen.0 as i32, self.screen.1 as i32, size.0 as i32, size.1 as i32);
        let kept = |edge| if self.bar == edge { kept as i32 } else { 0 };
        let along = |all: i32, of: i32, first| if plan.stretches() { kept(first) } else { (all - of) / 2 };
        let at = match self.dock {
            Edge::Top => (along(sw, w, Edge::Left), kept(Edge::Top)),
            Edge::Bottom => (along(sw, w, Edge::Left), sh - kept(Edge::Bottom) - h),
            Edge::Left => (kept(Edge::Left), along(sh, h, Edge::Top)),
            Edge::Right => (sw - kept(Edge::Right) - w, along(sh, h, Edge::Top)),
        };
        (plan, size, at)
    }

    /// Where the bar's surface begins on the screen, what has slid away of it
    /// beyond that.
    fn bar_from(&self) -> (i32, i32) {
        let (at, (sw, sh)) = (self.bar_at(), self.screen);
        let away = at.away as i32;
        match self.bar {
            Edge::Top => (0, -away),
            Edge::Bottom => (0, (sh - at.surface.1) as i32 + away),
            Edge::Left => (-away, 0),
            Edge::Right => ((sw - at.surface.0) as i32 + away, 0),
        }
    }

    fn bar_shape(&self, at: &BarAt, joined: &Joined) -> Item {
        let ends = joined.ends.map(|docks| if docks { 0.0 } else { self.curve as f32 });
        let (w, h) = at.surface;
        full::along(at.edge.side(), (w as f32 / self.scale, h as f32 / self.scale), at.deep as f32 / self.scale, ends, GREY)
    }

    /// The screen with the bar and the dock drawn on a surface each, as xiq
    /// does it.
    fn drawn(&self, fonts: &FontSet) -> Framebuf {
        let (at, (plan, size, dock_from), r) = (self.bar_at(), self.dock(), CpuRenderer::new(fonts));
        let joined = Joined::new(&plan, self.ext, GREY, size, &at);
        let bar = [self.bar_shape(&at, &joined)];
        let mut screen = Framebuf::new(self.screen.0, self.screen.1);
        let mut bars = Framebuf::new(at.surface.0, at.surface.1);
        {
            let (mut cache, mut b) = (Cache::default(), bars.view().with_scale(self.scale));
            cache.beside(&b, &joined.shapes, at.beside(), fonts);
            cache.under(&mut b, &bar, self.deco, along_the_screen(self.bar), fonts);
            r.render(&bar, &mut b);
            cache.leave(&mut b);
            cache.over(&mut b, self.deco);
        }
        let mut docks = Framebuf::new(size.0, size.1);
        {
            let (mut cache, shapes) = (Cache::default(), plan.shapes(self.ext, GREY));
            let mut whole = docks.view().with_scale(self.scale);
            let mut b = whole.clipped(plan.free());
            cache.under(&mut b, &shapes, self.deco, plan.sides(self.ext, self.scale), fonts);
            r.render(&shapes, &mut b);
            cache.over(&mut b, self.deco);
        }
        put(&mut screen, &bars, self.bar_from());
        put(&mut screen, &docks, dock_from);
        screen
    }

    /// The same as one surface as large as the screen would have it.
    fn at_once(&self, fonts: &FontSet) -> Framebuf {
        let (at, (plan, size, from)) = (self.bar_at(), self.dock());
        let joined = Joined::new(&plan, self.ext, GREY, size, &at);
        let (bx, by) = self.bar_from();
        let mut shapes = vec![self.bar_shape(&at, &joined)];
        moved(&mut shapes, bx as f32 / self.scale, by as f32 / self.scale);
        let mut docks = plan.shapes(self.ext, GREY);
        moved(&mut docks, from.0 as f32 / self.scale, from.1 as f32 / self.scale);
        shapes.extend(docks);
        let mut screen = Framebuf::new(self.screen.0, self.screen.1);
        let (mut cache, mut b) = (Cache::default(), screen.view().with_scale(self.scale));
        cache.under(&mut b, &shapes, self.deco, Open { top: true, right: true, bottom: true, left: true, ..Open::NONE }, fonts);
        CpuRenderer::new(fonts).render(&shapes, &mut b);
        cache.over(&mut b, self.deco);
        screen
    }
}

/// The sides of a bar there that lie at the screen's.
fn along_the_screen(bar: Edge) -> Open {
    let at = |edge: Edge| edge == bar || edge.vertical() != bar.vertical();
    Open { top: at(Edge::Top), right: at(Edge::Right), bottom: at(Edge::Bottom), left: at(Edge::Left), ..Open::NONE }
}

fn put(on: &mut Framebuf, one: &Framebuf, (x, y): (i32, i32)) {
    let (w, h) = (on.view().w as i32, on.view().h as i32);
    let (ow, oh) = { let px = one.size(); (px.0 as i32, px.1 as i32) };
    let mut view: Buf = on.view();
    for oy in 0..oh {
        for ox in 0..ow {
            let (tx, ty) = (x + ox, y + oy);
            if tx >= 0 && ty >= 0 && tx < w && ty < h {
                view.blend_cov(tx as u32, ty as u32, one.pixel(ox as u32, oy as u32), 255);
            }
        }
    }
}

/// How many pixels of two pictures differ by more than `least` in any channel,
/// the largest difference there is, and where that is.
fn apart(a: &Framebuf, b: &Framebuf, least: u32) -> (usize, u32, (u32, u32)) {
    let (w, h) = a.size();
    let differs = |x, y| {
        let (p, q) = (a.pixel(x, y), b.pixel(x, y));
        [0, 8, 16, 24].map(|by| (p >> by & 255).abs_diff(q >> by & 255)).into_iter().max().unwrap()
    };
    let all = || (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| (differs(x, y), (x, y)));
    let (most, at) = all().max().unwrap();
    (all().filter(|d| d.0 > least).count(), most, at)
}

/// Every way that a bar and a dock can touch.
fn all() -> impl Iterator<Item = Desk> {
    let looks = DockLook::ALL.iter().filter(|l| l.off_the_edge() != **l);
    looks.flat_map(|l| Edge::ALL.into_iter().flat_map(move |bar| Edge::ALL.map(|dock| Desk::new(bar, dock, *l)))).filter(|d| d.bar == d.dock || d.bar.vertical() != d.dock.vertical() && d.look.stretches())
}

/// Runs `check` for every way they can touch, a few at a time.
fn each(check: impl Fn(Desk, &FontSet) + Sync) {
    let all: Vec<Desk> = all().collect();
    std::thread::scope(|s| {
        for some in all.chunks(all.len().div_ceil(4)) {
            let check = &check;
            s.spawn(move || { let fonts = fonts(); some.iter().for_each(|d| check(*d, &fonts)) });
        }
    });
}

#[test]
fn a_bar_and_a_dock_that_touch_look_as_one_drawn_at_once() {
    each(|desk, fonts| {
        for (curve, scale, ext) in [(CURVE, 1.0, 1.0), (CURVE, 1.25, 1.0), (0, 1.0, 1.0), (CURVE, 1.0, 0.4), (CURVE, 1.25, 0.07), (CURVE, 1.0, 0.0)] {
            for width in [1.0, 3.0] {
                let desk = Desk { curve, scale, ext, deco: deco(width, false), ..desk };
                let (n, most, at) = apart(&desk.drawn(fonts), &desk.at_once(fonts), RIM);
                assert!(n <= 6 && most <= 64, "{desk:?}: {n} pixels, {most} at {at:?}");
            }
        }
    });
}

/// A bar that hides comes over the dock's surface, and the dock begins where
/// that ends: also while it is on its way.
#[test]
fn they_are_one_as_well_while_the_bar_slides_away() {
    each(|desk, fonts| {
        for (scale, away) in [(1.0, 0), (1.0, 17), (1.25, 10), (1.0, BAR + 6), (1.0, BAR + CURVE)] {
            let desk = Desk { away: Some(away), scale, ..desk };
            let (n, most, at) = apart(&desk.drawn(fonts), &desk.at_once(fonts), RIM);
            assert!(n <= 6 && most <= 64, "{desk:?}: {n} pixels, {most} at {at:?}");
        }
    });
}

#[test]
fn neither_lets_its_shadow_fall_on_the_other() {
    each(|desk, fonts| {
        let desk = Desk { deco: deco(0.0, true), ..desk };
        let (two, one) = (desk.drawn(fonts), desk.at_once(fonts));
        let (_, most, at) = apart(&two, &one, 0);
        assert!(most <= 40, "{desk:?}: {most} at {at:?}");
    });
}

/// What the test above would find of a bar that ends as if no dock were there.
#[test]
fn two_that_do_not_know_of_each_other_do_not_look_as_one() {
    let (desk, fonts) = (Desk::new(Edge::Top, Edge::Left, DockLook::Curved), fonts());
    let (at, (plan, size, _)) = (desk.bar_at(), desk.dock());
    let alone = Joined::new(&plan.with(None), 1.0, GREY, size, &at);
    assert_eq!(alone, Joined::default());
    let mut bars = Framebuf::new(at.surface.0, at.surface.1);
    let bar = [desk.bar_shape(&at, &alone)];
    let (mut cache, mut b) = (Cache::default(), bars.view());
    cache.under(&mut b, &bar, desk.deco, along_the_screen(desk.bar), &fonts);
    CpuRenderer::new(&fonts).render(&bar, &mut b);
    cache.over(&mut b, desk.deco);
    let mut two = desk.drawn(&fonts);
    put(&mut two, &bars, (0, 0));
    assert!(apart(&two, &desk.at_once(&fonts), RIM).0 > 100);
}

/// The bar's straight inner side goes over into the dock's in one curve.
#[test]
fn one_curve_leads_from_the_bar_into_the_dock() {
    let (desk, fonts) = (Desk { deco: deco(0.0, false), ..Desk::new(Edge::Top, Edge::Left, DockLook::Curved) }, fonts());
    let (screen, (plan, ..)) = (desk.drawn(&fonts), desk.dock());
    let deep = |x: u32| (0..desk.screen.1).take_while(|y| screen.pixel(x, *y) >> 24 > 127).count() as u32;
    let side = plan.deep();
    assert_eq!((deep(side - 1), deep(side + CURVE), deep(400)), (desk.screen.1, BAR, BAR));
    let curve: Vec<u32> = (side..=side + CURVE).map(deep).collect();
    assert!(curve.windows(2).all(|w| w[0] >= w[1]) && curve[0] > BAR + CURVE / 2, "{curve:?}");
    // The screen's other sides are as before: the dock curves into the bottom,
    // the bar into the right.
    assert_eq!(deep(desk.screen.0 - 1).min(BAR + CURVE), deep(desk.screen.0 - 1));
    assert!(deep(desk.screen.0 - 1) > BAR + CURVE / 2);
}

#[test]
fn the_dock_begins_after_a_bar_that_stays_and_follows_one_that_hides() {
    for edge in Edge::ALL {
        let plan = Plan::new(DockLook::Droplet, Size::default(), edge, 3, 900, 28);
        let bar = |over, most| plan.with(Some(Beside { edge, over, most, one: Some(CURVE) }));
        let screen = (1920, 1080);
        let stays = bar(0.0, 0).on_screen(screen, Kept { edge, by: BAR });
        assert_eq!(bar(BAR as f32, BAR).on_screen(screen, Kept::default()), stays, "{edge:?}");
        assert_eq!(bar(-5.0, BAR).on_screen(screen, Kept::default()), plan.on_screen(screen, Kept::default()), "{edge:?}");
        // Its icons go along, on a surface that has room for that.
        let ((w, h), icon) = (bar(BAR as f32, BAR).surface(), bar(BAR as f32, BAR).icon(0));
        assert!(icon.right() <= w && icon.bottom() <= h, "{edge:?}");
    }
}

/// What opens out of the bar begins at its inner side, and what is left of the
/// screen is the rest of it.
#[test]
fn panels_and_applets_are_beside_the_bar_at_every_edge() {
    use crate::bar::nowplaying::{Geom, F};
    let mut app = crate::app::input::tests::two_monitors(STYLE_FULL, 0);
    let o = &mut app.outs[0];
    (o.geom_w, o.geom_h, o.bar_style, o.bar_zone) = (1920, 1080, STYLE_FULL, 44);
    let g = Geom { margin_left: 700, top: 300, past: 0, w: 380 + 2 * F, h: 480, body_w: 380 };
    let (body, bar, f) = (380, o.bar_h() as i32, F as i32);
    for edge in Edge::ALL {
        o.bar_edge = edge;
        let ((x, y), free) = (o.panel_from(&g), o.free());
        let (at, left) = match edge {
            Edge::Top => ((700, bar), Rect::new(0, 44, 1920, 1036)),
            Edge::Bottom => ((700, 1080 - bar - 480), Rect::new(0, 0, 1920, 1036)),
            Edge::Left => ((bar - f, 300), Rect::new(44, 0, 1876, 1080)),
            Edge::Right => ((1920 - bar - body - f, 300), Rect::new(0, 0, 1876, 1080)),
        };
        assert_eq!(((x, y), free), (at, left), "{edge:?}");
    }
}

/// A panel of the bar opens past a dock that always is under the bar, and one
/// that is not in its way, or makes way itself, leaves it at the bar.
#[test]
fn a_panel_opens_past_a_dock_that_stays_at_the_bar_s_edge() {
    use crate::bar::nowplaying::{Geom, F};
    let mut app = crate::app::input::tests::two_monitors(STYLE_CURVED, 0);
    (app.outs[0].geom_w, app.outs[0].geom_h, app.outs[0].bar_style) = (1920, 1080, STYLE_CURVED);
    app.dock.set_on("A", true);
    app.dock.launcher = true;
    let g = Geom { margin_left: 1500, top: 700, past: 0, w: 300 + 2 * F, h: 200, body_w: 300 };
    for edge in Edge::ALL {
        app.bar_prefs.monitors.get_mut("A").unwrap().edge = edge;
        app.outs[0].bar_edge = edge;
        let (bar, other) = (app.outs[0].bar_h(), if edge == Edge::Top { Edge::Left } else { Edge::Top });
        let mut past = |at: Edge, look: DockLook, mode: super::super::Mode| {
            app.dock.set_edge("A", at);
            app.dock.set_look("A", look);
            app.dock.set_mode("A", mode);
            let n = app.dock_count();
            (app.dock_between(0, &g), app.dock_plan(0, n).deep())
        };
        let always = super::super::Mode::Always;
        let (by, deep) = past(edge, DockLook::Curved, always);
        assert!(deep > 0 && bar + by == bar + deep + full::FREE, "{edge:?}: {by} past a dock {deep} deep");
        assert_eq!(past(edge, DockLook::Droplet, always).0, 0, "{edge:?}: the short one is in the middle, beside it");
        assert_eq!(past(edge, DockLook::Curved, super::super::Mode::Autohide).0, 0, "{edge:?}: it makes way");
        assert_eq!(past(other, DockLook::Curved, always).0, 0, "{edge:?}: it is elsewhere");
    }
}

/// A bar at the right has notifications come out of it.
#[test]
fn notifications_come_out_of_a_bar_at_the_right() {
    let mut app = crate::app::input::tests::two_monitors(STYLE_FULL, 0);
    (app.outs[0].geom_w, app.outs[0].geom_h, app.outs[0].bar_style) = (1920, 1080, STYLE_FULL);
    app.dock.set_on("A", false);
    assert_eq!(app.right_face(0), None);
    app.bar_prefs.monitors.get_mut("A").unwrap().edge = Edge::Right;
    let bar = app.outs[0].bar_h();
    assert_eq!(app.right_face(0), Some((0, 1080, bar)));
    app.bar_prefs.monitors.get_mut("A").unwrap().clock_mode = 1;
    assert_eq!(app.right_face(0), None, "one that hides is not to be counted on");
}

/// The first notification is under the bar, and under a dock that lies there
/// and is long enough to be in its way.
#[test]
fn notifications_begin_below_a_dock_under_the_bar() {
    let mut app = crate::app::input::tests::two_monitors(STYLE_FULL, 0);
    (app.outs[0].geom_w, app.outs[0].geom_h, app.outs[0].bar_style) = (1920, 1080, STYLE_FULL);
    app.dock.enabled = true;
    app.dock.mode = crate::app::dock::Mode::Always;
    app.dock.set_edge("A", Edge::Top);
    let bar = app.outs[0].bar_h();
    app.dock.set_look("A", DockLook::Full);
    let deep = app.dock_plan(0, 3).deep();
    app.dock.launcher = true;
    app.dock_scan = Some(std::time::Instant::now());
    assert_eq!(app.top_right(0, 400), bar + deep);
    app.dock.set_look("A", DockLook::Droplet);
    assert_eq!(app.top_right(0, 400), bar, "in the middle of the edge it is in nobody's way");
    app.dock.set_edge("A", Edge::Bottom);
    app.dock.set_look("A", DockLook::Full);
    assert_eq!(app.top_right(0, 400), bar);
}
