//! The Theme page: colours and wallpapers, outline, shadow, frosting,
//! frame rate and applet snapping — the look of every xiq surface.

use super::*;

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

fn measure(_v: &View, _m: &Mon) -> u32 {
    7 * ROW_H
}

fn layout(c: &mut Ctx, _v: &View, _m: &Mon) {
    let bw = 150;
    let y = c.y;
    c.button(c.x1 - 2 * bw - 10, c.mid(y), bw, SEG_H, "Colours\u{2026}", Act::Colours);
    c.button(c.x1 - bw, c.mid(y), bw, SEG_H, "Wallpapers\u{2026}", Act::Wallpapers);
    c.label(y, "Colours & wallpapers", "");
    c.y += ROW_I;
    // Outline / shadow: the bar, launcher, dock, wallpapers and this panel
    // (applets have their own, in their right-click menu).
    let outline_labels: Vec<String> = N::OUTLINES.iter().map(|s| s.to_string()).collect();
    let y = c.y;
    c.label(y, "Outline", "bar, launcher, dock, wallpapers, settings");
    c.seg(c.x1 - 90 * 3, c.mid(y), 90, &outline_labels, Some(N::outline_mode() as usize), &|k| Act::Outline(k as u8));
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Shadow", "a soft drop shadow under the same");
    c.switch(c.x1 - 46, y, N::shadows(), Act::Shadow.target());
    c.y += ROW_I;
    // (Everything frosted includes the accents.)
    let frost_labels: Vec<String> = ["Off", "Accents", "Everything"].iter().map(|s| s.to_string()).collect();
    let on = if N::frost_contents() { 2 } else if N::frost_accents() { 1 } else { 0 };
    let y = c.y;
    c.label(y, "Frosted", "see-through accents, or all text too");
    c.seg(c.x1 - 96 * 3, c.mid(y), 96, &frost_labels, Some(on), &|k| Act::Frost(k as u8));
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Frost when blurred", "see-through bar and panels where the compositor blurs");
    c.switch(c.x1 - 46, y, N::frost_on_blur(), Act::FrostOnBlur.target());
    c.y += ROW_I;
    let fps_labels: Vec<String> = N::FPS_CHOICES.iter().map(|f| if *f == 0 { "Auto".to_string() } else { f.to_string() }).collect();
    let on = N::FPS_CHOICES.iter().position(|f| *f == N::fps_cap());
    let y = c.y;
    c.label(y, "Frame rate", "animations and redraws (Auto: the display's)");
    c.seg(c.x1 - 64 * 5, c.mid(y), 64, &fps_labels, on, &|k| Act::Fps(k as u8));
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Snap applets", "one gap from edges, the bar and other applets");
    c.switch(c.x1 - 46, y, N::snap_on(), Act::Snap.target());
    c.y += ROW_I;
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    match act {
        Act::Snap => {
            N::set_snap(!N::snap_on());
            crate::app::picker::save_theme();
        }
        Act::Outline(m) => {
            N::set_outline_mode(m);
            crate::app::picker::save_theme();
            app.forget_frames();
            app.dirty_dock();
        }
        Act::Shadow => {
            N::set_shadows(!N::shadows());
            crate::app::picker::save_theme();
            app.forget_frames();
            app.dirty_dock();
        }
        Act::FrostAccents => {
            N::set_frost_accents(!N::frost_accents());
            crate::app::picker::save_theme();
            app.forget_frames();
            app.dirty_dock();
        }
        Act::Frost(k) => {
            N::set_frost_accents(k >= 1);
            N::set_frost_contents(k >= 2);
            crate::app::picker::save_theme();
            app.forget_frames();
            app.dirty_dock();
        }
        Act::FrostOnBlur => {
            N::set_frost_on_blur(!N::frost_on_blur());
            crate::app::picker::save_theme();
            app.rebackground();
        }
        Act::Fps(k) => {
            N::set_fps_cap(N::FPS_CHOICES.get(k as usize).copied().unwrap_or(0));
            crate::app::picker::save_theme();
        }
        Act::FrostContents => {
            N::set_frost_contents(!N::frost_contents());
            crate::app::picker::save_theme();
            app.forget_frames();
            app.dirty_dock();
        }
        Act::Colours => {
            // The colour picker opens over the bar's menu spot.
            let here = app.settings.unwrap_or(0);
            app.toggle_settings();
            app.open_bar_menu(here, 0.0, 0.0);
            app.open_picker();
        }
        Act::Wallpapers => {
            let here = app.settings.unwrap_or(0);
            app.toggle_settings();
            app.toggle_carousel(here);
        }
        _ => return false,
    }
    true
}
