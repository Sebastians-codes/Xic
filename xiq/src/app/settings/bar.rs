//! The Bar page: this monitor's bar style, what it shows and where
//! (`arrange`), its size, and its parts that hang from it (now playing,
//! workspaces droplet, clock pill, reserved space).

use super::*;
use crate::bar::size::{FLOAT_WIDTHS, HEIGHTS, NOTCH_WIDTHS, ZOOMS};

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key: super::no_key, drag, capture: super::no_capture };

/// What is over the parts' columns: the style's row.
const ABOVE: u32 = ROW_H + tiles::height(BAR_STYLES.len());

fn measure(v: &View, m: &Mon) -> u32 {
    ABOVE + arrange::measure(v, m) + 9 * ROW_H
}

fn widths(style: u8) -> Option<[u8; 4]> {
    match style {
        STYLE_NOTCH => Some(NOTCH_WIDTHS),
        STYLE_FLOAT | STYLE_ISLANDS => Some(FLOAT_WIDTHS),
        _ => None,
    }
}

/// What is said of each style, and its picture.
const LOOKS: [(&str, &[tiles::Piece]); BAR_STYLES.len()] = [
    ("hides away; the clock pill hangs from the top", &[(18.0, 0.0, 64.0, 7.0, 3.0), (42.0, 7.0, 16.0, 6.0, 3.0)]),
    ("as wide as the screen", &[(0.0, 0.0, 100.0, 7.0, 0.0)]),
    ("a little off the screen's edges", &[(3.0, 3.0, 94.0, 7.0, 3.0)]),
    ("in pieces, each as wide as what is in it", &[(3.0, 3.0, 22.0, 7.0, 4.0), (38.0, 3.0, 24.0, 7.0, 4.0), (70.0, 3.0, 27.0, 7.0, 4.0)]),
    ("pieces that hang from the top edge", &[(0.0, 0.0, 22.0, 7.0, 3.0), (38.0, 0.0, 24.0, 7.0, 3.0), (73.0, 0.0, 27.0, 7.0, 3.0)]),
    ("its ends run down the screen's sides", &[(0.0, 0.0, 100.0, 7.0, 0.0), (0.0, 7.0, 2.0, 5.0, 0.0), (98.0, 7.0, 2.0, 5.0, 0.0)]),
    ("one piece, as wide as what is in it", &[(20.0, 3.0, 60.0, 7.0, 4.0)]),
];

fn layout(c: &mut Ctx, v: &View, m: &Mon) {
    let notch = m.bar.style == STYLE_NOTCH;
    let style = (m.bar.style as usize).min(LOOKS.len() - 1);
    let y = c.y;
    c.label(y, "Style", LOOKS[style].0);
    c.y += ROW_I;
    let pictures: Vec<_> = BAR_STYLES.iter().zip(LOOKS).map(|(name, (_, picture))| (*name, picture)).collect();
    c.tiles(&pictures, style, &Act::BarStyle);

    arrange::layout(c, v, m, ABOVE);

    let y = c.y;
    if let Some(widths) = widths(m.bar.style) {
        c.label(y, "Width", if notch { "" } else { "of the screen" });
        let labels = widths.map(|w| format!("{w}%"));
        let on = widths.iter().position(|w| *w == m.bar.size.width.clamp(widths[0], widths[3]));
        c.seg(c.x1 - 84 * 4, c.mid(y), 84, &labels, on, &|k| Act::BarWidth(k as u8));
    } else {
        c.label(y, "Width", if m.bar.style == STYLE_COMPACT { "as wide as what is in it" } else { "as wide as the screen" });
    }
    c.y += ROW_I;
    let names = ["Small", "Normal", "Large", "Largest"].map(String::from);
    let y = c.y;
    c.label(y, "Height", "");
    c.seg(c.x1 - 84 * 4, c.mid(y), 84, &names, HEIGHTS.iter().position(|h| *h == m.bar.size.height), &|k| Act::BarHeight(k as u8));
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Icons and text", "");
    c.seg(c.x1 - 84 * 4, c.mid(y), 84, &names, ZOOMS.iter().position(|z| *z == m.bar.size.zoom), &|k| Act::BarZoom(k as u8));
    c.y += ROW_I;

    let y = c.y;
    c.label(y, "Clock", "");
    c.switch(c.x1 - 46, y, m.bar.clock, Act::BarClock.target());
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Date", if notch { "in the middle of the open bar" } else { "beside the clock" });
    c.switch(c.x1 - 46, y, m.bar.date, Act::BarDate.target());
    c.y += ROW_I;
    let y = c.y;
    let sub = if notch { "the song droplet under the clock" } else { "the song beside the clock" };
    c.label(y, "Now playing", sub);
    c.switch(c.x1 - 46, y, m.bar.np, Act::BarNp.target());
    c.y += ROW_I;
    // (Same spot as the song droplet: they share it, the song cut shorter.)
    let y = c.y;
    let shared = m.bar.np;
    let why = if !notch {
        "notch only"
    } else if shared {
        "workspace dots beside the song while the bar is in"
    } else {
        "workspace dots beside the clock while the bar is in"
    };
    c.label(y, "Workspaces droplet", why);
    c.switch_if(c.x1 - 46, y, m.bar.ws_drop && notch, Act::BarWs.target(), notch);
    c.y += ROW_I;
    let clock_labels: Vec<String> = ["Always visible", "Autohide", "Dodge windows"].iter().map(|s| s.to_string()).collect();
    // (The notch's clock pill, or a classic bar itself: how it hides.)
    // (The clock off, the workspaces droplet in its place goes by it.)
    let y = c.y;
    let what = if !notch { "Behaviour" } else if !m.bar.clock && m.bar.ws_drop { "Droplet" } else { "Clock pill" };
    c.label(y, what, "");
    c.seg(c.x1 - 120 * 3, c.mid(y), 120, &clock_labels, Some(m.bar.clock_mode as usize), &|k| Act::ClockMode(k as u8));
    c.y += ROW_I;
    // (Only for an always-visible pill: a hiding one reserves nothing. A
    // classic bar always reserves its space.)
    let y = c.y;
    let can = m.bar.clock_mode == 0 && (!notch || m.bar.clock || m.bar.ws_drop);
    let why = match (notch, m.bar.clock, m.bar.clock_mode) {
        (false, _, 0) => "windows stay below the bar".to_string(),
        (false, _, 1) => "off while the bar is set to Autohide".to_string(),
        (false, _, _) => "off while the bar is set to Dodge windows".to_string(),
        (_, false, _) if !m.bar.ws_drop => "off while the clock and workspaces droplet are off".to_string(),
        (_, false, 0) => "windows stay below the workspaces droplet".to_string(),
        (_, _, 1) => "off while the clock pill is set to Autohide".to_string(),
        (_, _, 2) => "off while the clock pill is set to Dodge windows".to_string(),
        _ => "windows stay below the clock pill (the bar when pinned)".to_string(),
    };
    c.label(y, "Reserve space", &why);
    c.switch_if(c.x1 - 46, y, m.bar.reserve && can, Act::Reserve.target(), can);
    c.y += ROW_I;
}

fn drag(app: &mut AppState, target: Target, phase: DragPhase) -> bool {
    arrange::drag(app, target, phase, ABOVE)
}

fn press(app: &mut AppState, act: Act, _i: usize, name: &str) -> bool {
    let of = |all: [u8; 4], k: u8| all[k.min(3) as usize];
    let style = app.bar_prefs.of(name).style;
    match act {
        Act::BarNp => app.bar_prefs.edit(name, |b| b.np = !b.np),
        Act::BarWs => {
            app.bar_prefs.edit(name, |b| b.ws_drop = !b.ws_drop);
            if app.bar_prefs.of(name).ws_drop {
                app.ws_drop.set(0.0); // drop in fresh
                app.ws_drop.to(1.0);
            }
        }
        Act::BarClock => app.bar_prefs.edit(name, |b| b.clock = !b.clock),
        Act::BarDate => app.bar_prefs.edit(name, |b| b.date = !b.date),
        Act::ClockMode(m) => app.bar_prefs.edit(name, |b| b.clock_mode = m.min(2)),
        Act::BarStyle(s) => app.bar_prefs.edit(name, |b| b.style = s.min(BAR_STYLES.len() as u8 - 1)),
        Act::BarWidth(k) => {
            if let Some(widths) = widths(style) {
                app.bar_prefs.edit(name, |b| b.size.width = of(widths, k));
            }
        }
        Act::BarHeight(k) => app.bar_prefs.edit(name, |b| b.size.height = of(HEIGHTS, k)),
        Act::BarZoom(k) => app.bar_prefs.edit(name, |b| b.size.zoom = of(ZOOMS, k)),
        Act::Reserve => app.bar_prefs.edit(name, |b| b.reserve = !b.reserve),
        _ => return arrange::press(app, act, name),
    }
    app.redraw_all();
    true
}
