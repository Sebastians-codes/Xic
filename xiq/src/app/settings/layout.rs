//! The Layout page (T6): gaps, the preset column widths Mod+R cycles through,
//! and the default column width. Writes a managed `layout` section to
//! settings.kdl with only gaps / preset-column-widths / default-column-width —
//! never focus-ring / border / shadow, which the Theme page owns via xiq.kdl.
//! Pure models live in [`crate::services::niri_effects`].

use super::*;
use crate::launcher::Key;
use crate::services::niri_effects::{self, Layout, Width};

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key, drag: super::no_drag, capture: super::no_capture };

const GAPS: [f64; 6] = [0.0, 2.0, 4.0, 8.0, 12.0, 16.0];
const DEFAULT_LABELS: [&str; 5] = ["Auto", "1/3", "1/2", "2/3", "Full"];
const DEFAULT_WIDTHS: [Option<Width>; 5] = [None, Some(Width::Proportion(0.33333)), Some(Width::Proportion(0.5)), Some(Width::Proportion(0.66667)), Some(Width::Proportion(1.0))];

/// The page's mutable state (cloned into `View::layout`).
#[derive(Clone, Debug, PartialEq, Default)]
pub(in crate::app) struct State {
    pub loaded: bool,
    pub l: Layout,
    pub message: Option<String>,
    pub preset_text: String,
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
        match niri_effects::load_layout(&dir) {
            Ok(l) => self.l = l,
            Err(err) => self.message = Some(format!("read config: {err}")),
        }
    }
    fn reload(&mut self) {
        self.loaded = false;
        self.ensure_loaded();
    }
    fn row_count(&self) -> u32 {
        4 + self.l.presets.len() as u32
    }
}

fn measure(v: &View, _m: &Mon) -> u32 {
    v.layout.row_count() * ROW_H
}

fn width_label(w: &Width) -> String {
    match w {
        // Keep a decimal for whole proportions so 1.0 reads as "1.0", not "1".
        Width::Proportion(p) if *p == p.trunc() => format!("{p:.1}"),
        Width::Proportion(p) => super::xic::shown(&p.to_string()),
        Width::Fixed(n) => format!("{n}px"),
    }
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let st = &v.layout;
    let l = &st.l;
    // Gaps.
    let y = c.y;
    c.label(y, "Gaps", "space around windows");
    let gap_labels: Vec<String> = GAPS.iter().map(|g| format!("{g}")).collect();
    let on = GAPS.iter().position(|g| *g == l.gaps);
    c.seg(c.x1 - 50 * GAPS.len() as u32, c.mid(y), 50, &gap_labels, on, &|i| Act::LayGaps(i as u8));
    c.y += ROW_I;
    // Default column width.
    let y = c.y;
    c.label(y, "Default width", "new windows open at this");
    let labels: Vec<String> = DEFAULT_LABELS.iter().map(|s| s.to_string()).collect();
    let on = DEFAULT_WIDTHS.iter().position(|w| *w == l.default);
    c.seg(c.x1 - 56 * DEFAULT_LABELS.len() as u32, c.mid(y), 56, &labels, on, &|i| Act::LayDefault(i as u8));
    c.y += ROW_I;
    // Preset widths: add field + Add, then a row per preset with Remove.
    let y = c.y;
    c.label(y, "Preset widths", "Mod+R cycles these");
    let add_w = 64;
    field(c, c.x0 + 150, c.mid(y), c.x1 - c.x0 - 150 - add_w - 8, &st.preset_text, "0.5", Act::LayPresetAdd);
    c.button(c.x1 - add_w, c.mid(y), add_w, SEG_H, "Add", Act::LayPresetAdd);
    c.y += ROW_I;
    for (i, w) in l.presets.iter().enumerate() {
        let y = c.y;
        if let Some(r) = c.vr(c.x0 + 8, y, c.x1 - c.x0 - 80, ROW_H) {
            c.text(r, &width_label(w), N::fg(), 12.0, 0.0, HAlign::Left);
        }
        c.button(c.x1 - 72, c.mid(y), 64, SEG_H, "Remove", Act::LayPresetRemove(i as u8));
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

fn field(c: &mut Ctx, x: u32, y: i32, w: u32, text: &str, placeholder: &str, act: Act) {
    let Some(r) = c.vr(x, y, w, SEG_H) else { return };
    c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::hover_tint()).radius((SEG_H / 2) as f32), tag: None });
    let empty = text.is_empty();
    c.text(r, if empty { placeholder } else { text }, if empty { N::dim() } else { N::fg() }, 12.0, 0.0, HAlign::Left);
    let hy = r.y.max(c.vp.y);
    let hb = r.bottom().min(c.vp.bottom());
    let hr = Rect::new(r.x, hy, r.w, hb.saturating_sub(hy));
    let t = act.target();
    c.hits.push(Hit { area: hr, track: hr, target: t });
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    app.layout.ensure_loaded();
    match act {
        Act::LayGaps(i) => app.layout.l.gaps = GAPS.get(i as usize).copied().unwrap_or(4.0),
        Act::LayDefault(i) => app.layout.l.default = DEFAULT_WIDTHS.get(i as usize).copied().flatten(),
        Act::LayPresetAdd => {
            let Ok(p) = app.layout.preset_text.trim().parse::<f64>() else {
                app.layout.message = Some("Enter a proportion like 0.5.".to_string());
                return true;
            };
            if !(0.0 < p && p <= 1.0) {
                app.layout.message = Some("Proportion must be in (0, 1].".to_string());
                return true;
            }
            app.layout.l.presets.push(Width::Proportion(p));
            app.layout.preset_text.clear();
        }
        Act::LayPresetRemove(i) => {
            if (i as usize) < app.layout.l.presets.len() {
                app.layout.l.presets.remove(i as usize);
            }
        }
        _ => return false,
    }
    save(app);
    true
}

fn save(app: &mut AppState) {
    let Some(dir) = app.layout.dir() else { return };
    let l = app.layout.l.clone();
    match niri_effects::write_layout(&dir, &l) {
        Ok(()) => {
            app.layout.reload();
            app.layout.message = Some("Saved.".to_string());
        }
        Err(err) => app.layout.message = Some(err),
    }
}

fn key(app: &mut AppState, k: Key) -> bool {
    match k {
        Key::Text(t) => {
            app.layout.preset_text.push_str(&t);
            true
        }
        Key::Backspace => {
            app.layout.preset_text.pop();
            true
        }
        Key::BackAll => {
            app.layout.preset_text.clear();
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
    fn press_sets_gaps_and_default_and_saves() {
        let base = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let dir = base.join("test-tmp").join(format!("t6-lay-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "layout {\n    gaps 4\n}\ninclude optional=true \"settings.kdl\"\n").unwrap();
        let mut app = AppState::default();
        app.layout = State { dir_override: Some(dir.clone()), ..Default::default() };
        app.layout.ensure_loaded();
        assert!(press(&mut app, Act::LayGaps(3), 0, "A"));
        assert_eq!(app.layout.l.gaps, 8.0);
        assert!(press(&mut app, Act::LayDefault(0), 0, "A"));
        assert_eq!(app.layout.l.default, None);
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("gaps 8"));
        assert!(!text.contains("focus-ring"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn presets_add_validates_and_remove() {
        let base = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let dir = base.join("test-tmp").join(format!("t6-preset-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        let mut app = AppState::default();
        app.layout = State { loaded: true, dir_override: Some(dir.clone()), ..Default::default() };
        let n = app.layout.l.presets.len();
        app.layout.preset_text = "0.25".into();
        assert!(press(&mut app, Act::LayPresetAdd, 0, "A"));
        assert_eq!(app.layout.l.presets.len(), n + 1);
        assert_eq!(app.layout.l.presets.last(), Some(&Width::Proportion(0.25)));
        // Out of range refused.
        app.layout.preset_text = "1.5".into();
        press(&mut app, Act::LayPresetAdd, 0, "A");
        assert_eq!(app.layout.l.presets.len(), n + 1);
        assert!(app.layout.message.is_some());
        assert!(press(&mut app, Act::LayPresetRemove(0), 0, "A"));
        assert_eq!(app.layout.l.presets.len(), n);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn width_labels_keep_decimals() {
        assert_eq!(width_label(&Width::Proportion(1.0)), "1.0");
        assert_eq!(width_label(&Width::Proportion(0.5)), "0.5");
        assert_eq!(width_label(&Width::Proportion(1.0 / 3.0)), "0.333");
        assert_eq!(width_label(&Width::Fixed(1280)), "1280px");
    }

    #[test]
    fn layout_fits_the_page_box() {
        let f = {
            let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
            FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
        };
        let v = View {
            mons: vec![Mon { name: "A".into(), look: 0, size: (1920, 1080), scale: 1.0, bar: Default::default(), dock_on: false, dock_edge: Edge::Bottom, dock_mode: Mode::Dodge, dock_reserve: false }],
            here: 0, sel: 0, page: PAGE_LAYOUT, carry: None, missing: Vec::new(), bar_look: 0, idle: Default::default(), night: Default::default(), niri: true, xic: None,
            monitors: Default::default(), kb: Default::default(), effects: Default::default(), layout: state(), autostart: Default::default(), input: Default::default(),
        };
        let d = super::super::layout(&v, None, &f, &SetAnim::default(), 0);
        let h = super::super::height(&v);
        assert!(d.hits.iter().any(|hit| hit.target == Act::LayGaps(2).target()));
        assert!(d.hits.iter().any(|hit| hit.target == Act::LayPresetRemove(0).target()));
        for hit in &d.hits {
            if matches!(hit.target, Target::Setting(24, ..)) {
                continue;
            }
            assert!(hit.area.x >= SIDE_W + PAD && hit.area.right() <= W - PAD, "{:?} outside", hit.area);
            assert!(hit.area.bottom() <= h - PAD + 1, "{:?} below", hit.area);
        }
    }
}