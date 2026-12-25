//! The Dock page: this monitor's dock edge, behaviour and reserved space.

use super::*;

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

/// What a bar or a dock can do when windows come near, as `Mode::ALL` has it.
pub(super) const HIDES: [&str; 3] = ["Stays", "Hides", "Hides from windows"];

fn layout(c: &mut Ctx, v: &View, m: &Mon) {
    c.group("Dock");
    c.toggle("Show the dock", "your apps at an edge of this screen", m.dock_on, Act::DockOn);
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
    everywhere(c, v, "dock");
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
    match act {
        Act::DockOn => {
            let on = !app.dock_on(i);
            app.set_dock_on(i, on);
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
        Act::Everywhere => {
            let (on, edge, mode, reserve) = (app.dock_on(i), app.dock_edge(i), app.dock_mode(i), app.dock_reserve(i));
            let others: Vec<String> = app.outs.iter().map(|o| o.name.clone()).filter(|n| !n.is_empty() && n != name).collect();
            app.dock_set(|s| {
                for n in &others {
                    s.set_edge(n, edge);
                    s.set_mode(n, mode);
                    s.set_reserve(n, reserve);
                    s.set_on(n, on);
                }
            });
        }
        _ => return false,
    }
    true
}
