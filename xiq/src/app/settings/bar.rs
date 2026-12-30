//! The Bar page: this monitor's bar style, what it shows and where
//! (`arrange`), its size, and its parts that hang from it (now playing,
//! workspaces droplet, clock pill, reserved space).

use super::*;
use crate::bar::size::{FLOAT_WIDTHS, HEIGHTS, NOTCH_WIDTHS, ZOOMS};

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag, capture: super::no_capture };

/// Four of the styles in a row.
const ACROSS: usize = 4;
/// What is over the parts' own card: that of the styles, and both headings.
pub(super) const ABOVE: u32 = 2 * GROUP_H + 3 * CARD_PAD as u32 + GROUP_GAP as u32 + 2 * ROW_H + tiles::height(BAR_STYLES.len(), ACROSS);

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
    c.group("Style");
    c.label(c.y, BAR_STYLES[style], LOOKS[style].0);
    c.also("style look shape");
    c.y += ROW_I;
    let pictures: Vec<_> = BAR_STYLES.iter().zip(LOOKS).map(|(name, (_, picture))| (*name, tiles::Picture::Pieces(picture))).collect();
    c.tiles(ACROSS, &pictures, style, &Act::BarStyle);
    if notch {
        c.label(c.y, "Edge", "the notch hangs from the top");
        c.y += ROW_I;
    } else {
        let on = Edge::ALL.iter().position(|e| *e == m.bar.edge);
        c.choose("Edge", "", &Edge::ALL.map(|e| e.label()), on, &|e| Act::BarEdge(e as u8));
    }
    c.also("position place side top bottom left right move");

    c.group("What is on it");
    arrange::layout(c, v, m, ABOVE);

    c.group("Size");
    let names = ["Small", "Normal", "Large", "Largest"];
    c.choose("Height", "", &names, HEIGHTS.iter().position(|h| *h == m.bar.size.height), &|k| Act::BarHeight(k as u8));
    c.choose("Icons and text", "", &names, ZOOMS.iter().position(|z| *z == m.bar.size.zoom), &|k| Act::BarZoom(k as u8));
    c.also("scale font larger smaller");
    match widths(m.bar.style) {
        Some(widths) => {
            let labels = widths.map(|w| format!("{w}%"));
            let on = widths.iter().position(|w| *w == m.bar.size.width.clamp(widths[0], widths[3]));
            c.choose("Width", "a share of the screen's", &labels.each_ref().map(String::as_str), on, &|k| Act::BarWidth(k as u8));
        }
        None => {
            c.label(c.y, "Width", if m.bar.style == STYLE_COMPACT { "this style is as wide as what is in it" } else { "this style is as wide as the screen" });
            c.y += ROW_I;
        }
    }

    // (A classic bar has the clock and the date among its parts.)
    c.group(if notch { "Clock and song" } else { "Song" });
    if notch {
        c.toggle("Clock", "", m.bar.clock, Act::BarClock);
        c.also("time");
        c.toggle("Date", "in the middle of the open bar", m.bar.date, Act::BarDate);
        c.also("day calendar");
    }
    let sub = if notch { "the song hangs under the clock" } else { "the song, left of what is in the middle" };
    c.toggle("Now playing", sub, m.bar.np, Act::BarNp);
    c.also("music song media");
    if notch {
        // (Same spot as the song droplet: they share it, the song cut shorter.)
        let why = if m.bar.np { "beside the song while the bar is hidden" } else { "by the clock while the bar is hidden" };
        c.toggle("Workspace dots", why, m.bar.ws_drop, Act::BarWs);
        c.also("droplet desktops");
    }

    c.group("When windows are near");
    // (The notch's clock pill, or a classic bar itself: how it hides. The
    // clock off, the workspaces droplet in its place goes by it.)
    let what = if !notch { "The bar" } else if !m.bar.clock && m.bar.ws_drop { "The workspace dots" } else { "The clock" };
    c.choose(what, "", &dock::HIDES, Some(m.bar.clock_mode as usize), &|k| Act::ClockMode(k as u8));
    c.also("behaviour autohide dodge always visible");
    // (Only for an always-visible pill: a hiding one reserves nothing.)
    let can = m.bar.clock_mode == 0 && (!notch || m.bar.clock || m.bar.ws_drop);
    let why = match (notch, m.bar.clock, m.bar.clock_mode) {
        (_, _, 1..) => "only while it stays",
        (false, ..) => "windows stay clear of the bar",
        (_, false, _) if !m.bar.ws_drop => "only with the clock or the workspace dots",
        (_, false, _) => "windows stay below the workspace dots",
        _ => "windows stay below the clock",
    };
    c.toggle_if("Keep its space free", why, m.bar.reserve && can, Act::Reserve, can);
    c.also("reserve space");
    dock::everywhere(c, v, "bar");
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
        Act::BarEdge(e) => app.bar_prefs.edit(name, |b| b.edge = Edge::ALL[e as usize % 4]),
        Act::BarStyle(s) => app.bar_prefs.edit(name, |b| b.style = s.min(BAR_STYLES.len() as u8 - 1)),
        Act::BarWidth(k) => {
            if let Some(widths) = widths(style) {
                app.bar_prefs.edit(name, |b| b.size.width = of(widths, k));
            }
        }
        Act::BarHeight(k) => app.bar_prefs.edit(name, |b| b.size.height = of(HEIGHTS, k)),
        Act::BarZoom(k) => app.bar_prefs.edit(name, |b| b.size.zoom = of(ZOOMS, k)),
        Act::Reserve => app.bar_prefs.edit(name, |b| b.reserve = !b.reserve),
        Act::Everywhere => {
            let this = app.bar_prefs.of(name);
            let others: Vec<String> = app.outs.iter().map(|o| o.name.clone()).filter(|n| !n.is_empty() && n != name).collect();
            for n in others {
                app.bar_prefs.edit(&n, |b| *b = crate::app::scale::BarMon { look: b.look, ..this });
            }
        }
        _ => return arrange::press(app, act, name),
    }
    app.redraw_all();
    true
}
