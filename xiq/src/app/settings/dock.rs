//! The Dock page: this monitor's dock, its look, edge, behaviour and reserved
//! space.

use super::*;
use crate::app::dock::{ICONS, Plan, Size};
use crate::bar::size::{FLOAT_WIDTHS, HEIGHTS};
use crate::config::Look;

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

/// What a bar or a dock can do when windows come near, as `Mode::ALL` has it.
pub(super) const HIDES: [&str; 3] = ["Stays", "Hides", "Hides from windows"];

/// Three looks in a row.
const ACROSS: usize = 3;
/// How small the dock is in its picture.
const SMALL: f32 = 0.28;

/// A dock with that look and size at that edge of a screen as large as a tile,
/// a few apps on it.
fn picture(look: DockLook, size: Size, edge: Edge, color: N::Rgba) -> Vec<Item> {
    let (w, h) = tiles::size(ACROSS);
    let real = |v: u32| (v as f32 / SMALL) as u32;
    let screen = (real(w), real(h));
    let upright = matches!(edge, Edge::Left | Edge::Right);
    let (icons, whole) = if upright { (3, screen.1) } else { (5, screen.0) };
    let plan = Plan::new(look, size, edge, icons, whole, 0);
    let mut items = plan.shapes(1.0, color);
    // (Those on a shelf stand out of it, and are to be seen there too.)
    let bg = N::solid(N::menu_bg());
    let app = Style::default().bg(if look == DockLook::Shelf { mix(N::solid(color), bg, 0.45) } else { bg }).radius(plan.by_icon(10.0));
    items.extend((0..icons as u32).map(|k| Item::Panel { rect: plan.icon(plan.start(k)), style: app, tag: None }));
    let (x, y) = plan.origin(screen, Default::default());
    crate::ui::scene::translate_items(&mut items, x.max(0) as u32, y.max(0) as u32);
    crate::ui::scene::scale_items(&mut items, SMALL);
    items
}

fn layout(c: &mut Ctx, v: &View, m: &Mon) {
    c.group("Dock");
    c.toggle("Show the dock", "your apps at an edge of this screen", m.dock_on, Act::DockOn);
    c.label(c.y, "Look", m.dock_look.about());
    c.also("dock style shape floating islands tabs shelf full curved droplet");
    c.y += ROW_I;
    let looks: Vec<_> = DockLook::ALL
        .iter()
        .map(|l| (l.name(), tiles::Picture::Items(picture(*l, m.dock_size, m.dock_edge, if *l == m.dock_look { N::accent() } else { N::dim() }))))
        .collect();
    c.tiles(ACROSS, &looks, DockLook::ALL.iter().position(|l| *l == m.dock_look).unwrap_or(0), &Act::DockLook);
    let on = m.dock_on.then(|| Edge::ALL.iter().position(|e| *e == m.dock_edge)).flatten();
    c.choose("Edge", "", &Edge::ALL.map(|e| e.label()), on, &|e| Act::DockEdge(e as u8));
    c.also("position place side");
    let on = Mode::ALL.iter().position(|x| *x == m.dock_mode);
    c.choose("When windows are near", "", &HIDES, on, &|k| Act::DockMode(k as u8));
    c.also("behaviour autohide dodge hide");
    let can = m.dock_on && m.dock_mode == Mode::Always;
    let why = if !m.dock_on {
        "only while the dock is shown"
    } else if m.dock_mode != Mode::Always {
        "only while it stays"
    } else {
        "windows stay clear of the dock"
    };
    c.toggle_if("Keep its space free", why, m.dock_reserve && can, Act::DockReserve, can);
    c.also("reserve space");
    c.toggle("The launcher's icon", "before your apps, on every screen", m.dock_launcher, Act::DockLauncher);
    c.also("start menu apps logo x button");
    size(c, m);
    everywhere(c, v, "dock");
}

fn size(c: &mut Ctx, m: &Mon) {
    c.group("Size");
    let names = ["Small", "Normal", "Large", "Largest"];
    c.choose("Height", "the same choice as the bar's has them match", &names, HEIGHTS.iter().position(|h| *h == m.dock_size.height), &|k| Act::DockHeight(k as u8));
    c.also("size thickness larger smaller bar match");
    c.choose("Icons", "", &names, ICONS.iter().position(|i| *i == m.dock_size.icons), &|k| Act::DockIcons(k as u8));
    c.also("size scale larger smaller");
    if m.dock_look.widens() {
        let labels = FLOAT_WIDTHS.map(|w| format!("{w}%"));
        let [a, b, d, e] = labels.each_ref().map(String::as_str);
        // (The first: as long as what is on it.)
        let on = m.dock_size.width.map_or(Some(0), |v| FLOAT_WIDTHS.iter().position(|w| *w == v).map(|k| k + 1));
        c.choose("Width", "a share of the screen's", &["Its apps", a, b, d, e], on, &|k| Act::DockWidth(k as u8));
        c.also("size length long");
    } else {
        c.label(c.y, "Width", if m.dock_look.stretches() { "this look is as long as the screen's edge" } else { "this look is as wide as what is on it" });
        c.y += ROW_I;
    }
}

/// Offers that what is chosen for this monitor holds for the others too.
pub(super) fn everywhere(c: &mut Ctx, v: &View, what: &str) {
    if v.mons.len() > 1 {
        c.group("All screens");
        c.push(&format!("The same {what} everywhere"), "makes the other screens like this one", ("Copy to the others", 160), Act::Everywhere);
        c.also("copy apply all monitors");
    }
}

fn press(app: &mut AppState, act: Act, i: usize, name: &str) -> bool {
    let of = |all: [u8; 4], k: u8| all[k.min(3) as usize];
    match act {
        Act::DockHeight(k) => app.dock_set(|s| s.set_size(name, |z| z.height = of(HEIGHTS, k))),
        Act::DockIcons(k) => app.dock_set(|s| s.set_size(name, |z| z.icons = of(ICONS, k))),
        Act::DockWidth(k) => app.dock_set(|s| s.set_size(name, |z| z.width = k.checked_sub(1).map(|k| of(FLOAT_WIDTHS, k)))),
        Act::DockOn => {
            let on = !app.dock_on(i);
            app.set_dock_on(i, on);
        }
        Act::DockLook(l) => {
            app.dock_set(|s| s.set_on(name, true));
            app.set_dock_look(i, DockLook::ALL[l as usize % DockLook::ALL.len()]);
        }
        Act::DockEdge(e) => {
            let edge = Edge::ALL[e as usize % 4];
            app.dock_set(|s| {
                s.set_edge(name, edge);
                s.set_on(name, true);
            });
        }
        Act::DockMode(m) => app.dock_set(|s| s.set_mode(name, Mode::ALL[m as usize % 3])),
        Act::DockReserve => {
            let r = !app.dock.reserve_of(name);
            app.dock_set(|s| s.set_reserve(name, r));
        }
        Act::DockLauncher => app.dock_set(|s| s.launcher = !s.launcher),
        Act::Everywhere => {
            let (on, edge, mode, reserve, look) = (app.dock_on(i), app.dock_edge(i), app.dock_mode(i), app.dock_reserve(i), app.dock_look(i));
            let size = app.dock.size_of(name);
            let others: Vec<String> = app.outs.iter().map(|o| o.name.clone()).filter(|n| !n.is_empty() && n != name).collect();
            app.dock_set(|s| {
                for n in &others {
                    s.set_edge(n, edge);
                    s.set_mode(n, mode);
                    s.set_reserve(n, reserve);
                    s.set_size(n, |z| *z = size);
                    s.set_on(n, on);
                }
            });
            for k in (0..app.outs.len()).filter(|k| *k != i) {
                app.set_dock_look(k, look);
            }
        }
        _ => return false,
    }
    true
}
