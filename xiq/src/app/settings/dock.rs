//! The Dock page: this monitor's dock edge, behaviour and reserved space.

use super::*;

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

fn measure(_v: &View, _m: &Mon) -> u32 {
    3 * ROW_H
}

fn layout(c: &mut Ctx, _v: &View, m: &Mon) {
    let edge_labels: Vec<String> = Edge::ALL.iter().map(|e| e.label().to_string()).collect();
    let ecell = 72;
    let y = c.y;
    c.label(y, "Show", "");
    let ex = c.x1 - ecell * 4;
    c.switch(ex - 46 - 16, y, m.dock_on, Act::DockOn.target());
    let on = m.dock_on.then(|| Edge::ALL.iter().position(|e| *e == m.dock_edge)).flatten();
    c.seg(ex, c.mid(y), ecell, &edge_labels, on, &|e| Act::DockEdge(e as u8));
    c.y += ROW_I;
    let mode_labels: Vec<String> = Mode::ALL.iter().map(|x| x.label().to_string()).collect();
    let y = c.y;
    c.label(y, "Behaviour", "");
    let on = Mode::ALL.iter().position(|x| *x == m.dock_mode);
    c.seg(c.x1 - 120 * 3, c.mid(y), 120, &mode_labels, on, &|k| Act::DockMode(k as u8));
    c.y += ROW_I;
    let y = c.y;
    let can = m.dock_on && m.dock_mode == Mode::Always;
    let why = if !m.dock_on {
        "off while the dock is hidden here".to_string()
    } else if m.dock_mode != Mode::Always {
        format!("off while the dock is set to {}", m.dock_mode.label())
    } else {
        "windows stay clear of the dock's edge".to_string()
    };
    c.label(y, "Reserve space", &why);
    c.switch_if(c.x1 - 46, y, m.dock_reserve && can, Act::DockReserve.target(), can);
    c.y += ROW_I;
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
                s.set_edge(&name, edge);
                s.set_on(&name, true);
            });
        }
        Act::DockMode(m) => app.dock_set(|s| s.set_mode(&name, Mode::ALL[m as usize % 3])),
        Act::DockReserve => {
            let r = !app.dock.reserve_of(&name);
            app.dock_set(|s| s.set_reserve(&name, r));
        }
        _ => return false,
    }
    true
}
