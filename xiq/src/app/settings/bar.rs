//! The Bar page: this monitor's bar style and parts (now playing,
//! workspaces droplet, clock pill, reserved space).

use super::*;

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

fn measure(_v: &View, _m: &Mon) -> u32 {
    6 * ROW_H
}

fn layout(c: &mut Ctx, _v: &View, m: &Mon) {
    let styles: Vec<String> = BAR_STYLES.iter().map(|s| s.to_string()).collect();
    let notch = m.bar.style == STYLE_NOTCH;
    let y = c.y;
    let sub = if notch { "hides away; the clock pill hangs from the top" } else { "always there: tray, volume, network, battery" };
    c.label(y, "Style", sub);
    c.seg(c.x1 - 96 * 3, c.mid(y), 96, &styles, Some(m.bar.style as usize), &|k| Act::BarStyle(k as u8));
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
    let y = c.y;
    c.label(y, "Clock", "");
    c.switch(c.x1 - 46, y, m.bar.clock, Act::BarClock.target());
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

fn press(app: &mut AppState, act: Act, _i: usize, name: &str) -> bool {
    match act {
        Act::BarNp => {
            app.bar_prefs.edit(&name, |b| b.np = !b.np);
            app.redraw_all();
        }
        Act::BarWs => {
            app.bar_prefs.edit(&name, |b| b.ws_drop = !b.ws_drop);
            if app.bar_prefs.of(&name).ws_drop {
                app.ws_drop.set(0.0); // drop in fresh
                app.ws_drop.to(1.0);
            }
            app.redraw_all();
        }
        Act::BarClock => {
            app.bar_prefs.edit(&name, |b| b.clock = !b.clock);
            app.redraw_all();
        }
        Act::ClockMode(m) => {
            app.bar_prefs.edit(&name, |b| b.clock_mode = m.min(2));
            app.redraw_all();
        }
        Act::BarStyle(s) => {
            app.bar_prefs.edit(&name, |b| b.style = s.min(STYLE_FLOAT));
            app.redraw_all();
        }
        Act::Reserve => {
            app.bar_prefs.edit(&name, |b| b.reserve = !b.reserve);
            app.redraw_all();
        }
        _ => return false,
    }
    true
}
