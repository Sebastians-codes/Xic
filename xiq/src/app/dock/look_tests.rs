use super::*;
use crate::ui::render::fb::Framebuf;
use crate::ui::render::font::{FontSet, Painter};
use crate::ui::scene::CpuRenderer;

const SCREEN: (u32, u32) = (1920, 1080);
const GREY: N::Rgba = [40, 40, 40, 255];

fn plan(look: DockLook, edge: Edge, icons: impl Into<Icons>, room: u32) -> Plan {
    Plan::new(look, Size::default(), edge, icons, if edge.vertical() { SCREEN.1 } else { SCREEN.0 }, room)
}

fn all() -> impl Iterator<Item = (DockLook, Edge)> {
    DockLook::ALL.iter().flat_map(|l| Edge::ALL.map(|e| (*l, e)))
}

fn fonts() -> FontSet {
    let p = |l: &[&str]| l.iter().find_map(|p| Painter::new(p).ok()).unwrap();
    FontSet::new(p(&N::MONO_FONTS), p(&N::SANS_FONTS))
}

/// Which pixels of its surface the dock covers when it is that far out.
fn covered(p: &Plan, ext: f32, fonts: &FontSet) -> impl Fn(u32, u32) -> bool {
    let (w, h) = p.surface();
    let mut fb = Framebuf::new(w, h);
    CpuRenderer::new(fonts).render(&p.shapes(ext, GREY), &mut fb.view());
    move |x, y| fb.pixel(x, y) >> 24 > 250
}

/// A rectangle of the surface as it lies from the edge: how far along, how
/// deep, how long and how thick.
fn from_edge(p: &Plan, r: Rect) -> [u32; 4] {
    let (w, h) = p.surface();
    match p.edge {
        Edge::Bottom => [r.x, h - r.bottom(), r.w, r.h],
        Edge::Top => [r.x, r.y, r.w, r.h],
        Edge::Left => [r.y, r.x, r.h, r.w],
        Edge::Right => [r.y, w - r.right(), r.h, r.w],
    }
}

fn inside(r: Rect, of: Rect) -> bool {
    r.x >= of.x && r.y >= of.y && r.right() <= of.right() && r.bottom() <= of.bottom()
}

#[test]
fn a_dragged_icon_lands_where_it_is_dropped() {
    let icons = Icons { pinned: 4, open: 2 };
    for &look in DockLook::ALL {
        let p = plan(look, Edge::Bottom, icons, 0);
        let cell = p.cell() as f64;
        let to = |k: u32, by: f64| icons.slot(&p, k as usize, p.start(k) as f64 + by);
        assert_eq!([to(0, 0.0), to(0, cell), to(0, cell * 0.4)], [Some(0), Some(1), Some(0)], "{look:?}: under half a cell it stays");
        assert_eq!([to(3, -2.0 * cell), to(1, 9999.0), to(2, -9999.0)], [Some(1), Some(3), Some(0)], "{look:?}: a pinned one stays pinned");
        assert_eq!([to(4, 0.0), to(4, -10.0), to(5, -cell), to(4, 9999.0)], [None; 4], "{look:?}: on its side it is not pinned");
        assert_eq!([to(4, -cell), to(5, -2.0 * cell), to(5, -9999.0)], [Some(3), Some(3), Some(0)], "{look:?}");
        // With its middle just before the line between the parts, and on it.
        let line = (p.start(3) + p.side() + p.start(4)) as f64 / 2.0 - p.side() as f64 / 2.0;
        assert_eq!([-1.0, 0.0].map(|by| icons.slot(&p, 4, line + by)), [Some(4), None], "{look:?}");
        let none = Icons { pinned: 0, open: 2 };
        assert_eq!([none.slot(&p, 0, 0.0), none.slot(&p, 1, cell), none.slot(&p, 1, -40.0)], [None, None, Some(0)], "{look:?}");
    }
}

/// What is only open is a little off the pinned apps, with a line between them
/// where the dock is in one piece.
#[test]
fn what_is_only_open_is_a_part_of_its_own() {
    for (look, edge) in all() {
        let p = plan(look, edge, Icons { pinned: 2, open: 2 }, 28);
        let starts: Vec<u32> = (0..4).map(|k| p.start(k)).collect();
        let (cell, part) = (p.cell(), p.measures().part);
        assert_eq!(starts, [0, cell, 2 * cell + part, 3 * cell + part], "{look:?} {edge:?}");
        let along = |r: Rect| { let r = from_edge(&p, r); (r[0], r[0] + r[2]) };
        for k in 0..4 {
            let (icon, takes) = (along(p.icon(p.start(k))), along(p.takes(k as usize)));
            assert!(takes.0 <= icon.0 && takes.1 >= icon.1, "{look:?} {edge:?}");
        }
        let whole = Rect::new(0, 0, p.surface().0, p.surface().1);
        assert!(inside(p.icon(p.start(3)), whole), "{look:?} {edge:?}");
        assert_eq!(p.divider().is_none(), matches!(look, DockLook::Islands | DockLook::Tabs));
        if let Some(line) = p.divider() {
            let line = along(line);
            assert!(along(p.icon(p.start(1))).1 < line.0 && line.1 < along(p.icon(p.start(2))).0, "{look:?} {edge:?}");
        }
        for icons in [Icons { pinned: 4, open: 0 }, Icons { pinned: 0, open: 4 }] {
            let one = plan(look, edge, icons, 28);
            assert!(one.divider().is_none() && one == plan(look, edge, 4, 28), "{look:?} {edge:?}");
        }
    }
}

/// At the height its measures were drawn up in.
#[test]
fn a_droplet_is_where_its_measures_have_it() {
    let size = Size { height: 60, ..Size::default() };
    let p = Plan::new(DockLook::Droplet, size, Edge::Bottom, 3, SCREEN.0, 0);
    assert_eq!(p.surface(), (3 * 56 + 12 + 24, 60));
    assert_eq!([p.icon(0), p.icon(56)], [Rect::new(24, 8, 44, 44), Rect::new(80, 8, 44, 44)]);
    assert_eq!(p.shapes(1.0, GREY), [Item::Rise { x: 12.0, bottom: 60.0 + PAST, w: 180.0, ext: 60.0 + PAST, fillet: 12.0, radius: 18.0, color: GREY }]);
    assert_eq!(p.on_screen(SCREEN, Kept::default()), Rect::new(870, 1020, 180, 60));
    let dot = |x: f32, color| Item::Pill { x, y: 54.0, w: 4.0, h: 4.0, color };
    assert_eq!(p.marks(p.icon(0), 1, true), [dot(44.0, N::accent())]);
}

#[test]
fn it_is_the_same_dock_at_every_edge() {
    for &look in DockLook::ALL {
        let of = |edge| {
            // (As long, so that one that takes all of its edge compares too.)
            let p = Plan::new(look, Size::default(), edge, 4, 900, 28);
            let rects = [p.icon(0), p.icon(p.cell()), p.takes(2), p.seen(0.4), p.seen(1.0)];
            (rects.map(|r| from_edge(&p, r)), p.on_screen((900, 900), Kept::default()).w.max(p.on_screen((900, 900), Kept::default()).h))
        };
        for edge in Edge::ALL {
            assert_eq!(of(edge), of(Edge::Bottom), "{look:?} {edge:?}");
        }
    }
}

#[test]
fn the_icons_lie_on_it_or_stand_on_the_shelf() {
    let fonts = fonts();
    for (look, edge) in all() {
        let p = plan(look, edge, 4, 28);
        let on = covered(&p, 1.0, &fonts);
        for k in 0..4 {
            let r = p.icon(k * p.cell());
            assert!(inside(r, p.seen(1.0)) && inside(r, p.takes(k as usize)), "{look:?} {edge:?}");
            let corners = [(r.x, r.y), (r.right() - 1, r.y), (r.x, r.bottom() - 1), (r.right() - 1, r.bottom() - 1)];
            let n = corners.into_iter().filter(|(x, y)| on(*x, *y)).count();
            assert_eq!(n, if look == DockLook::Shelf { 2 } else { 4 }, "{look:?} {edge:?}");
        }
    }
}

/// Neither do two icons take the same place of the pointer's.
#[test]
fn apps_with_a_piece_each_are_apart() {
    for (look, edge) in all() {
        let p = plan(look, edge, 5, 0);
        for k in 0..4 {
            let r = Rect::intersect(p.takes(k), p.takes(k + 1));
            assert!(r.w == 0 || r.h == 0, "{look:?} {edge:?}");
        }
        assert_eq!(p.shapes(1.0, GREY).len(), if look.in_pieces() { 5 } else { 1 });
    }
}

/// The strip that calls a hidden dock back stays its own while it comes out: a
/// pointer resting on it is not left behind.
#[test]
fn a_dock_coming_out_keeps_the_strip_that_called_it() {
    let small = Size { height: 36, ..Size::default() };
    for ((look, edge), size) in all().flat_map(|a| [(a, Size::default()), (a, small)]) {
        let p = Plan::new(look, size, edge, 3, 1000, 28);
        let [sx, sy, sw, sh] = p.input(0.0);
        for k in 0..=1000 {
            let [x, y, w, h] = p.input(k as f32 / 1000.0);
            assert!(x <= sx && y <= sy && x + w >= sx + sw && y + h >= sy + sh, "{look:?} {edge:?} at {k}");
        }
        let strip = from_edge(&p, Rect::new(sx as u32, sy as u32, sw as u32, sh as u32));
        assert_eq!((strip[1], strip[3]), (0, TRIGGER), "at the very edge");
    }
}

#[test]
fn nothing_shows_of_one_that_is_in_and_all_that_shows_is_uncovered() {
    let fonts = fonts();
    for (look, edge) in all() {
        let p = plan(look, edge, 3, 28);
        let (w, h) = p.surface();
        for ext in [0.0, 0.1, 0.3, 0.7, 1.0] {
            let (on, seen) = (covered(&p, ext, &fonts), p.seen(ext));
            let beyond = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).filter(|(x, y)| on(*x, *y)).any(|(x, y)| !inside(Rect::new(x, y, 1, 1), seen));
            assert!(!beyond, "{look:?} {edge:?} at {ext}");
        }
    }
}

/// Also while it comes and goes, and at whichever edge.
#[test]
fn the_focused_apps_tile_is_all_of_its_piece() {
    for edge in Edge::ALL {
        let p = plan(DockLook::Islands, edge, 3, 28);
        for ext in [0.2, 0.8, 1.0] {
            let tile = p.behind(p.icon(p.cell()), true, false, ext);
            let color = crate::widgets::with_alpha(N::accent(), 0.22);
            assert_eq!(tile, [p.shapes(ext, color)[1].clone()], "{edge:?} at {ext}");
        }
        assert!(p.behind(p.icon(0), false, false, 1.0).is_empty());
    }
}

/// One off its edge has a line all round, but while it is cut off there.
#[test]
fn the_sides_beyond_the_screen_have_no_line() {
    let open = |look, edge, ext| plan(look, edge, 3, 0).open(ext);
    let left = Open { left: true, ..Open::NONE };
    assert_eq!(open(DockLook::Droplet, Edge::Left, 1.0), left);
    assert_eq!(open(DockLook::Floating, Edge::Left, 1.0), Open::NONE);
    assert_eq!(open(DockLook::Islands, Edge::Left, 0.5), left);
    assert_eq!(open(DockLook::Full, Edge::Left, 1.0), Open { top: true, bottom: true, ..left });
    assert_eq!(open(DockLook::Full, Edge::Top, 1.0), Open { left: true, right: true, ..Open::TOP });
    assert_eq!(open(DockLook::Curved, Edge::Left, 1.0), Open { top: true, bottom: true, ..left });
}

#[test]
fn one_as_long_as_its_edge_has_the_icons_in_the_middle() {
    let p = plan(DockLook::Full, Edge::Bottom, 3, 28);
    assert_eq!(p.surface().0, 1920, "and no room for a shadow beyond the screen");
    assert_eq!(p.on_screen(SCREEN, Kept::default()), Rect::new(0, 1036, 1920, 44));
    assert_eq!((p.icon(0).x + p.icon(2 * p.cell()).right()) / 2, 960);
    let side = Plan::new(DockLook::Full, Size::default(), Edge::Right, 3, 1040, 28);
    let bar = Kept { edge: Edge::Top, by: 40 };
    assert_eq!((side.on_screen(SCREEN, bar), side.origin(SCREEN, bar).1), (Rect::new(1876, 40, 44, 1040), 40));
}

/// As the bar that is curved, and alike at both its ends.
#[test]
fn the_ends_of_a_curved_one_run_on_into_the_screens_sides() {
    let fonts = fonts();
    for edge in Edge::ALL {
        let (p, full) = (plan(DockLook::Curved, edge, 3, 28), plan(DockLook::Full, edge, 3, 28));
        assert_eq!((p.deep(), p.on_screen(SCREEN, Kept::default())), (full.deep(), full.on_screen(SCREEN, Kept::default())), "windows keep as clear of it");
        let on = covered(&p, 1.0, &fonts);
        let long = if edge.vertical() { SCREEN.1 } else { SCREEN.0 };
        // How deep it is there, along its edge.
        let deep = |along: u32| {
            let from_edge = |deep| p.at(along, deep, 1, 1);
            (0..p.deep() + CURVE).take_while(|d| { let r = from_edge(*d); on(r.x, r.y) }).count() as u32
        };
        for along in [0, 1, 4, 9, CURVE, long / 2] {
            assert!(deep(along).abs_diff(deep(long - 1 - along)) <= 1, "{edge:?}: {} and {}", deep(along), deep(long - 1 - along));
        }
        assert!(deep(0) > p.deep() + CURVE / 2 && deep(4) > p.deep() && deep(0) > deep(4), "{edge:?}: {}", deep(0));
        assert_eq!(deep(long / 2), p.deep(), "{edge:?}");
        let ends = p.at(0, p.deep(), long, 1);
        let [x, y, w, h] = p.input(1.0).map(|v| v as u32);
        assert_eq!(Rect::intersect(ends, Rect::new(x, y, w, h)).w.min(1) * Rect::intersect(ends, Rect::new(x, y, w, h)).h, 0, "{edge:?}: what is between them is not the dock's");
        assert!(inside(ends, p.seen(1.0)), "{edge:?}");
    }
}

#[test]
fn a_window_more_is_a_mark_more_up_to_three() {
    for (look, edge) in all() {
        let p = plan(look, edge, 2, 28);
        let marks = |n| p.marks(p.icon(0), n, false).len();
        assert_eq!([0, 1, 2, 3, 9].map(marks), [0, 1, 2, 3, 3]);
    }
}

#[test]
fn length_grows_with_icons() {
    for &look in DockLook::ALL.iter().filter(|l| !l.stretches()) {
        let long = |n| plan(look, Edge::Bottom, n, 0).surface().0;
        assert_eq!(long(3) - long(2), plan(look, Edge::Bottom, 2, 0).cell());
        assert_eq!(long(0), long(1), "never nothing");
    }
}

/// `XIQ_PREVIEW=/path.ppm XIQ_EDGE=0 cargo test dock_preview -- --ignored`: all
/// looks, one under the other, over a picture. `XIQ_EXT` is how far out they
/// are, `XIQ_SCALE` the UI's size, `XIQ_LINE` the border's style,
/// `XIQ_ALPHA` the background's, `XIQ_HEIGHT` its height, `XIQ_ICONS` theirs.
#[test]
#[ignore]
fn dock_preview() {
    use crate::ui::render::deco::{Cache, Deco};
    let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
    crate::config::accents::of_preview();
    let number = |name: &str, or: f32| std::env::var(name).ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(or);
    let edge = Edge::ALL[number("XIQ_EDGE", 0.0) as usize % 4];
    let (ext, sc, fonts) = (number("XIQ_EXT", 1.0), number("XIQ_SCALE", 1.0), fonts());
    N::border::set_style(number("XIQ_LINE", 1.0) as u8);
    let deco = Deco { line: N::border::line(), shadow: true, sheen: false };
    let mut bg = N::bar_bg();
    bg[3] = number("XIQ_ALPHA", bg[3] as f32) as u8;
    let long = 640;
        let size = Size { height: number("XIQ_HEIGHT", 44.0) as u8, icons: number("XIQ_ICONS", 73.0) as u8, width: None };
    let docks: Vec<Plan> = DockLook::ALL.iter().map(|l| Plan::new(*l, size, edge, Icons { pinned: 3, open: 3 }, long, 28)).collect();
    let up = |v: u32| crate::app::up(v, sc);
    // Each at its edge of a screen of its own.
    let cell = if edge.vertical() { (120, long) } else { (long, 120) };
    let n = docks.len() as u32;
    let (w, h) = if edge.vertical() { (up(cell.0) * n, up(cell.1)) } else { (up(cell.0), up(cell.1) * n) };
    let mut out = vec![0u8; (w * h * 3) as usize];
    let tints = [[230u8, 90, 70], [90, 170, 240], [120, 200, 120], [240, 190, 80], [180, 120, 230], [80, 200, 200]];
    for (k, p) in docks.iter().enumerate() {
        let (sw, sh) = p.surface();
        let (pw, ph) = (up(sw), up(sh));
        let mut fb = Framebuf::new(pw, ph);
        let shapes = p.shapes(ext, bg);
        let mut items: Vec<Item> = p.line().into_iter().collect();
        for i in 0..6u32 {
            let r = p.icon(p.start(i));
            let (windows, focused) = ([1, 2, 0, 3, 1, 1][i as usize], i == 1);
            items.extend(p.behind(r, focused, i == 4, ext));
            let [a, b, c] = tints[i as usize];
            items.push(Item::Panel { rect: r, style: Style::default().bg([a, b, c, 255]).radius(10.0), tag: None });
            items.extend(p.marks(r, windows, focused));
        }
        let mut cache = Cache::default();
        let r = CpuRenderer::new(&fonts);
        let mut b = fb.view().with_scale(sc);
        cache.under(&mut b, &shapes, deco, p.open(ext), &fonts);
        r.render(&shapes, &mut b);
        cache.over(&mut b, deco);
        r.render(&items, &mut b.clipped(p.seen(ext)));
        let (ox, oy) = p.origin(cell, Kept::default());
        let (ox, oy) = ((ox as f32 * sc) as i32, (oy as f32 * sc) as i32);
        let (cx, cy) = if edge.vertical() { (k as u32 * up(cell.0), 0) } else { (0, k as u32 * up(cell.1)) };
        for y in 0..up(cell.1) {
            for x in 0..up(cell.0) {
                let (lx, ly) = (x as i32 - ox, y as i32 - oy);
                let over = if lx >= 0 && ly >= 0 && lx < pw as i32 && ly < ph as i32 { fb.pixel(lx as u32, ly as u32) } else { 0 };
                let t = (x + y) as f32 / (up(cell.0) + up(cell.1)) as f32;
                let under = [70.0 + 90.0 * t, 110.0 + 40.0 * t, 150.0 - 40.0 * t];
                let at = (((cy + y) * w + cx + x) * 3) as usize;
                for (c, shift) in [16, 8, 0].into_iter().enumerate() {
                    out[at + c] = ((over >> shift & 255) as f32 + under[c] * (1.0 - (over >> 24) as f32 / 255.0)).min(255.0) as u8;
                }
            }
        }
    }
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    ppm.extend(out);
    std::fs::write(path, ppm).unwrap();
}
