//! The Look page: colours and wallpapers, border, shadow and frosting, how
//! things move — the look of every xiq surface — and how large it all is on
//! each monitor.

use super::*;

pub(super) const PAGE: PageMod = PageMod { layout, press, key: super::no_key, drag: super::no_drag, capture: super::no_capture };

fn layout(c: &mut Ctx, v: &View, m: &Mon) {
    c.group("Colours");
    c.push("Colours", "the accent and the background", ("Choose\u{2026}", 110), Act::Colours);
    c.also("theme accent background");
    c.push("Wallpaper", "colours can follow it", ("Choose\u{2026}", 110), Act::Wallpapers);
    c.also("background picture");
    let count = N::accents::count();
    let says = match count {
        1 => "one colour for all that stands out",
        2 => "another for levels, sliders and graphs",
        _ => "a third for stars, marks and hints",
    };
    c.choose("Accents", says, &["One", "Two", "Three"], Some(count as usize - 1), &|k| Act::Accents(k as u8 + 1));
    c.also("accent colours how many number second third wallpaper multiple");

    // One for all there is; an applet can only be without it.
    c.group("Border");
    let style = N::border::style();
    let says = match style {
        N::border::BLEND if count > 1 => "through your accents, round the bar, panels and windows",
        _ => "round the bar, panels and windows",
    };
    c.choose("Border", says, &N::border::STYLES, Some(style as usize), &|k| Act::Border(k as u8));
    c.also("outline focus ring frame line windows applets dock accent gradient two colours");
    if style != N::border::OFF {
        let widths: Vec<String> = (1..=N::border::WIDEST).map(|w| w.to_string()).collect();
        let widths: Vec<&str> = widths.iter().map(String::as_str).collect();
        c.choose("Border width", "in pixels, the same everywhere", &widths, Some(N::border::width() as usize - 1), &|k| Act::BorderWidth(k as u8 + 1));
        c.also("outline focus ring frame line thickness size");
    }

    c.group("Panels");
    c.toggle("Shadow", "a soft one under the bar, dock and panels", N::shadows(), Act::Shadow);
    // (Frosted text has the accents with it.)
    let on = if N::frost_contents() { 2 } else if N::frost_accents() { 1 } else { 0 };
    c.choose("Frosted", "on the bar, applets and borders", &["Nothing", "Accents", "Accents and text"], Some(on), &|k| Act::Frost(k as u8));
    c.also("glass transparent see-through blur everything contents");
    c.toggle("Frosted glass where there is blur", "the bar and panels let blurred windows shine through", N::frost_on_blur(), Act::FrostOnBlur);
    c.also("transparent see-through");

    c.group("Motion");
    let rates: Vec<String> = N::FPS_CHOICES.iter().map(|f| if *f == 0 { "Auto".to_string() } else { f.to_string() }).collect();
    let rates: Vec<&str> = rates.iter().map(String::as_str).collect();
    let on = N::FPS_CHOICES.iter().position(|f| *f == N::fps_cap());
    c.choose("Most pictures a second", "Auto: as many as the screen shows", &rates, on, &|k| Act::Fps(k as u8));
    c.also("frame rate fps animations hz");
    c.toggle("Applets snap into place", "to the edges, the bar and each other", N::snap_on(), Act::Snap);
    c.also("widgets grid");

    if v.mons.len() > 1 {
        c.group("On one screen");
        let names: Vec<&str> = v.mons.iter().map(|m| m.called.as_str()).collect();
        c.choose("Screen", "the two below are for this one", &names, Some(v.sel), &|k| Act::Tab(k as u8));
    } else {
        c.group("On this screen");
    }
    let sizes: Vec<String> = STEPS.iter().map(|s| format!("{}%", (s * 100.0).round())).collect();
    let sizes: Vec<&str> = sizes.iter().map(String::as_str).collect();
    let on = STEPS.iter().position(|s| (s - m.scale).abs() < 0.01);
    c.choose("Size", "of the bar, dock and panels", &sizes, on, &|s| Act::Scale(s as u8));
    c.also("scale zoom larger smaller");
    // (Everything of xiq's except the applets, which have their own looks.)
    c.choose("Background", "of the bar, dock and panels", &crate::app::widget::LOOKS, Some(m.look as usize), &|l| Act::BarLook(l as u8));
}

fn press(app: &mut AppState, act: Act, i: usize, name: &str) -> bool {
    match act {
        Act::Scale(s) => {
            if let Some(&v) = STEPS.get(s as usize) {
                app.set_ui_scale(i, v);
            }
        }
        Act::BarLook(l) => {
            app.bar_prefs.edit(name, |b| b.look = Some(l));
            app.redraw_all();
        }
        Act::Snap => {
            N::set_snap(!N::snap_on());
            crate::app::picker::save_theme();
        }
        Act::Border(style) => {
            N::border::set_style(style);
            drawn_anew(app);
        }
        Act::BorderWidth(width) => {
            N::border::set_width(width);
            drawn_anew(app);
        }
        Act::Shadow => {
            N::set_shadows(!N::shadows());
            drawn_anew(app);
        }
        Act::Frost(k) => {
            N::set_frost_accents(k >= 1);
            N::set_frost_contents(k >= 2);
            drawn_anew(app);
        }
        Act::Accents(n) => {
            N::accents::set_count(n);
            drawn_anew(app);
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

fn drawn_anew(app: &mut AppState) {
    crate::app::picker::save_theme();
    app.forget_frames();
    app.dirty_dock();
    // The windows' borders with the rest, not at the next tick.
    app.export_theme();
}
