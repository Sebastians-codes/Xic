//! The Effects page (T6): blur on/off and its parameters, window opacity for
//! active/inactive windows with the exclusion list, and corner radius. Writes
//! managed `blur` / `window-rule` overrides to settings.kdl (later rules win);
//! the opacity overrides carry the exclusion list so kept-opaque apps stay
//! opaque. Pure models live in [`crate::services::niri_effects`].

use super::*;
use crate::launcher::Key;
use crate::services::niri_effects::{self, Effects};

pub(super) const PAGE: PageMod = PageMod { layout, press, key, drag: super::no_drag, capture: super::no_capture };

const PASSES: [u32; 6] = [0, 1, 2, 3, 4, 5];
const OFFSET: [f64; 5] = [0.0, 2.0, 4.0, 6.0, 8.0];
const NOISE: [f64; 5] = [0.0, 0.02, 0.03, 0.05, 0.1];
const SAT: [f64; 6] = [0.0, 0.5, 1.0, 1.2, 1.5, 2.0];
const OPACITY: [f64; 6] = [1.0, 0.95, 0.9, 0.85, 0.8, 0.7];
const RADIUS: [f64; 6] = [0.0, 8.0, 12.0, 16.0, 20.0, 24.0];

/// The page's mutable state (cloned into `View::effects`).
#[derive(Clone, Debug, PartialEq, Default)]
pub(in crate::app) struct State {
    pub loaded: bool,
    pub e: Effects,
    pub message: Option<String>,
    pub excl_text: String,
    pub dir_override: Option<std::path::PathBuf>,
}

impl State {
    fn dir(&self) -> Option<std::path::PathBuf> {
        if let Some(d) = &self.dir_override {
            return Some(d.clone());
        }
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config/niri"))
    }
    pub(super) fn ensure_loaded(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Some(dir) = self.dir() else { return };
        match niri_effects::load_effects(&dir) {
            Ok(e) => self.e = e,
            Err(err) => self.message = Some(format!("read config: {err}")),
        }
    }
    fn reload(&mut self) {
        self.loaded = false;
        self.ensure_loaded();
    }
}

fn pos<T: PartialEq>(choices: &[T], v: &T) -> Option<usize> {
    choices.iter().position(|c| c == v)
}

fn labels<T: std::fmt::Display>(choices: &[T]) -> Vec<String> {
    choices.iter().map(|c| c.to_string()).collect()
}

/// A label + segmented choices row.
fn seg_row<T: PartialEq + std::fmt::Display>(c: &mut Ctx, y: i32, name: &str, sub: &str, choices: &[T], cur: &T, act: &dyn Fn(usize) -> Act) {
    c.label(y, name, sub);
    let cell = 50;
    let on = pos(choices, cur);
    c.seg(c.x1 - cell * choices.len() as u32, c.mid(y), cell, &labels(choices), on, act);
    c.y += ROW_I;
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let st = &v.effects;
    let e = &st.e;
    let y = c.y;
    c.label(y, "Blur", "frosted background behind windows");
    c.switch(c.x1 - SWITCH_W, y, e.blur_on, Act::EffBlur.target());
    c.y += ROW_I;
    seg_row(c, c.y, "Passes", "blur strength", &PASSES, &e.passes, &|i| Act::EffPasses(i as u8));
    seg_row(c, c.y, "Offset", "blur spread", &OFFSET, &e.offset, &|i| Act::EffOffset(i as u8));
    seg_row(c, c.y, "Noise", "grain (anti-banding)", &NOISE, &e.noise, &|i| Act::EffNoise(i as u8));
    seg_row(c, c.y, "Saturation", "background colour", &SAT, &e.saturation, &|i| Act::EffSat(i as u8));
    seg_row(c, c.y, "Opacity · active", "focused windows", &OPACITY, &e.opacity_active, &|i| Act::EffOpActive(i as u8));
    seg_row(c, c.y, "Opacity · inactive", "other windows", &OPACITY, &e.opacity_inactive, &|i| Act::EffOpInactive(i as u8));
    seg_row(c, c.y, "Corner radius", "window corners", &RADIUS, &e.corner_radius, &|i| Act::EffRadius(i as u8));
    // Exclusions: add field + Add, then a row per exclusion with Remove.
    let y = c.y;
    c.label(y, "Keep opaque", "app-id regexes kept opaque");
    let add_w = 64;
    c.field(c.x0 + 260, c.mid(y), c.x1 - c.x0 - 260 - add_w - 8, &st.excl_text, "^app-id$", false, Act::EffExclAdd);
    c.button(c.x1 - add_w, c.mid(y), add_w, SEG_H, "Add", Act::EffExclAdd);
    c.y += ROW_I;
    for (i, pat) in e.exclusions.iter().enumerate() {
        let y = c.y;
        if let Some(r) = c.vr(c.x0 + 8, y, c.x1 - c.x0 - 80, ROW_H) {
            c.text(r, pat, N::fg(), 12.0, 0.0, HAlign::Left);
        }
        c.button(c.x1 - 72, c.mid(y), 64, SEG_H, "Remove", Act::EffExclRemove(i as u8));
        c.y += ROW_I;
    }
    let y = c.y;
    if let Some(msg) = &st.message {
        if let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) {
            c.text(r, msg, N::quiet_ink(N::accent()), 11.0, 0.0, HAlign::Left);
        }
    }
    c.y += ROW_I;
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    app.effects.ensure_loaded();
    match act {
        Act::EffBlur => app.effects.e.blur_on = !app.effects.e.blur_on,
        Act::EffPasses(i) => app.effects.e.passes = PASSES.get(i as usize).copied().unwrap_or(3),
        Act::EffOffset(i) => app.effects.e.offset = OFFSET.get(i as usize).copied().unwrap_or(4.0),
        Act::EffNoise(i) => app.effects.e.noise = NOISE.get(i as usize).copied().unwrap_or(0.03),
        Act::EffSat(i) => app.effects.e.saturation = SAT.get(i as usize).copied().unwrap_or(1.2),
        Act::EffOpActive(i) => app.effects.e.opacity_active = OPACITY.get(i as usize).copied().unwrap_or(0.95),
        Act::EffOpInactive(i) => app.effects.e.opacity_inactive = OPACITY.get(i as usize).copied().unwrap_or(0.90),
        Act::EffRadius(i) => app.effects.e.corner_radius = RADIUS.get(i as usize).copied().unwrap_or(20.0),
        Act::EffExclAdd => {
            let pat = app.effects.excl_text.trim().to_string();
            if pat.is_empty() {
                return true;
            }
            if !app.effects.e.exclusions.contains(&pat) {
                app.effects.e.exclusions.push(pat);
            }
            app.effects.excl_text.clear();
        }
        Act::EffExclRemove(i) => {
            if (i as usize) < app.effects.e.exclusions.len() {
                app.effects.e.exclusions.remove(i as usize);
            }
        }
        _ => return false,
    }
    save(app);
    true
}

fn save(app: &mut AppState) {
    let Some(dir) = app.effects.dir() else { return };
    let e = app.effects.e.clone();
    match niri_effects::write_effects(&dir, &e) {
        Ok(()) => {
            app.effects.reload();
            app.effects.message = Some("Saved.".to_string());
        }
        Err(err) => app.effects.message = Some(err),
    }
}

fn key(app: &mut AppState, k: Key) -> bool {
    match k {
        Key::Text(t) => {
            app.effects.excl_text.push_str(&t);
            true
        }
        Key::Backspace => {
            app.effects.excl_text.pop();
            true
        }
        Key::BackAll => {
            app.effects.excl_text.clear();
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State { loaded: true, ..Default::default() }
    }

    #[test]
    fn press_sets_values_and_saves() {
        let base = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let dir = base.join("test-tmp").join(format!("t6-eff-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "blur {\n    passes 3\n}\ninclude optional=true \"settings.kdl\"\n").unwrap();
        let mut app = AppState::default();
        app.effects = State { dir_override: Some(dir.clone()), ..Default::default() };
        app.effects.ensure_loaded();
        assert!(press(&mut app, Act::EffPasses(4), 0, "A"));
        assert_eq!(app.effects.e.passes, 4);
        assert!(press(&mut app, Act::EffBlur, 0, "A"));
        assert!(!app.effects.e.blur_on);
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("off"), "blur off written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn exclusions_add_and_remove() {
        let base = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let dir = base.join("test-tmp").join(format!("t6-excl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        let mut app = AppState::default();
        app.effects = State { loaded: true, dir_override: Some(dir.clone()), ..Default::default() };
        app.effects.excl_text = "^flow$".into();
        assert!(press(&mut app, Act::EffExclAdd, 0, "A"));
        assert_eq!(app.effects.e.exclusions, vec!["^flow$"]);
        assert!(app.effects.excl_text.is_empty());
        // Adding a duplicate is a no-op.
        app.effects.excl_text = "^flow$".into();
        press(&mut app, Act::EffExclAdd, 0, "A");
        assert_eq!(app.effects.e.exclusions.len(), 1);
        assert!(press(&mut app, Act::EffExclRemove(0), 0, "A"));
        assert!(app.effects.e.exclusions.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn key_edits_the_exclusion_field() {
        let mut app = AppState::default();
        app.effects = state();
        assert!(key(&mut app, Key::Text("^x".into())));
        assert_eq!(app.effects.excl_text, "^x");
        assert!(key(&mut app, Key::Backspace));
        assert_eq!(app.effects.excl_text, "^");
    }

    #[test]
    fn layout_fits_the_page_box() {
        let f = {
            let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
            FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
        };
        let mut st = state();
        st.e.exclusions = vec!["^flow$".into()];
        let v = View { page: PAGE_EFFECTS, niri: true, effects: st, ..super::super::tests::view(1) };
        let d = super::super::layout(&v, None, &f, &SetAnim::default(), 0);
        let h = super::super::height(&v);
        assert!(d.hits.iter().any(|hit| hit.target == Act::EffBlur.target()));
        assert!(d.hits.iter().any(|hit| hit.target == Act::EffExclRemove(0).target()));
        for hit in &d.hits {
            if hit.area.x < SIDE_W || hit.area.y < PAD + TITLE_H {
                continue; // (not the page's)
            }
            assert!(hit.area.x >= X0 && hit.area.right() <= X1, "{:?} outside", hit.area);
            assert!(hit.area.bottom() <= h - PAD + 1, "{:?} below", hit.area);
        }
    }
}