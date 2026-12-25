//! The Autostart page (niri): `spawn-at-startup` entries from every source.
//! niri *accumulates* these (multipart, no override), so entries that live in
//! config.kdl / other includes are read-only; only the managed entries in
//! settings.kdl can be added / edited / removed / toggled. A disabled managed
//! entry is kept out of settings.kdl and remembered in xiq's state file, so
//! toggling never touches the read-only sources.
//!
//! The list / edit model is pure; only load/save touch the filesystem, and
//! never in tests.

use super::*;
use crate::services::niri_cfg::{self, Settings, Spawn};

/// One `spawn-at-startup` entry as the page shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub command: Vec<String>,
    /// File it came from (display tag).
    pub source: String,
    /// Lives in settings.kdl (editable), else read-only.
    pub managed: bool,
    pub enabled: bool,
}

/// The command editor (space-joined words; split on save).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edit {
    /// Index into `entries` of the managed entry being edited; None = new.
    pub idx: Option<usize>,
    pub command: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub entries: Vec<Entry>,
    pub sel: usize,
    pub edit: Option<Edit>,
    pub message: Option<String>,
    pub loaded: bool,
    /// Tests point this at a temp dir instead of ~/.config/niri.
    pub dir_override: Option<std::path::PathBuf>,
}

impl State {
    fn dir(&self) -> Option<std::path::PathBuf> {
        if let Some(d) = &self.dir_override {
            return Some(d.clone());
        }
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config/niri"))
    }
    fn row_count(&self) -> u32 {
        // head + status + list + controls (+ editor while open)
        3 + self.entries.len() as u32 + if self.edit.is_some() { 2 } else { 0 }
    }
    fn selected(&self) -> Option<&Entry> {
        self.entries.get(self.sel)
    }
}

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key, drag: super::no_drag, capture: super::no_capture };

fn measure(v: &View, _m: &Mon) -> u32 {
    v.autostart.row_count() * ROW_H
}

fn join(cmd: &[String]) -> String {
    super::keybinds::join_words(cmd)
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let st = &v.autostart;
    // Head: Add + Refresh.
    let y = c.y;
    let bw = 84;
    c.button(c.x1 - 2 * bw - 8, c.mid(y), bw, SEG_H, "Add", Act::AsAdd);
    c.button(c.x1 - bw, c.mid(y), bw, SEG_H, "Refresh", Act::AsRefresh);
    c.label(y, "Programs", "run when niri starts");
    c.y += ROW_I;
    // Status.
    let y = c.y;
    if let Some(m) = &st.message {
        if let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) {
            c.text(r, m, N::quiet_ink(N::accent()), 11.0, 0.0, HAlign::Left);
        }
    }
    c.y += ROW_I;

    if let Some(edit) = &st.edit {
        let y = c.y;
        c.label(y, "Command", "program and arguments, space-separated");
        c.y += ROW_I;
        let y = c.y;
        let bw = 84;
        c.field(c.x0, c.mid(y), c.x1 - c.x0 - 2 * bw - 16, &edit.command, "e.g. waybar --config …", true, Act::AsSave);
        c.button(c.x1 - 2 * bw - 8, c.mid(y), bw, SEG_H, "Save", Act::AsSave);
        c.button(c.x1 - bw, c.mid(y), bw, SEG_H, "Cancel", Act::AsCancel);
        c.y += ROW_I;
    }

    // The list: managed first, then read-only.
    for (i, e) in st.entries.iter().enumerate() {
        let y = c.y;
        let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) else { c.y += ROW_I; continue };
        let t = Act::AsSelect(i as u8).target();
        let on = i == st.sel;
        let bg = if on { N::sel_tint() } else if c.hover == Some(t) { N::hover_tint() } else { [0, 0, 0, 0] };
        if bg[3] > 0 {
            c.items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius(8.0), tag: None });
        }
        let col = if e.enabled { N::fg() } else { N::dim() };
        let label = if e.enabled { join(&e.command) } else { format!("{}  (off)", join(&e.command)) };
        c.text(Rect::new(r.x + 10, r.y, r.w - 120, r.h), &label, col, 12.0, 0.0, HAlign::Left);
        let tag = if e.managed { "settings".to_string() } else { e.source.clone() };
        c.text(Rect::new(r.x + r.w - 108, r.y, 98, r.h), &tag, N::dim(), 10.0, 0.0, HAlign::Right);
        let hr = c.hr(r);
        c.hits.push(Hit { area: hr, track: hr, target: t });
        c.y += ROW_I;
    }

    // Controls for the selected entry.
    let y = c.y;
    let sel = st.selected();
    let managed = sel.map(|e| e.managed).unwrap_or(false);
    if managed {
        let bw = 92;
        c.button(c.x1 - 3 * bw - 16, c.mid(y), bw, SEG_H, "Edit", Act::AsEdit);
        c.button(c.x1 - 2 * bw - 8, c.mid(y), bw, SEG_H, if sel.map(|e| e.enabled).unwrap_or(true) { "Disable" } else { "Enable" }, Act::AsToggle);
        c.button(c.x1 - bw, c.mid(y), bw, SEG_H, "Remove", Act::AsRemove);
        c.label(y, "Selected", "managed in settings.kdl");
    } else if sel.is_some() {
        c.label(y, "Selected", "read-only: lives outside settings.kdl");
    } else {
        c.label(y, "Selected", "nothing selected");
    }
    c.y += ROW_I;
}

// ------------------------------------------------------------------ glue --

/// Where disabled managed entries are remembered: beside the override dir in
/// tests, else xiq's state dir.
fn state_path(override_dir: Option<&std::path::Path>) -> std::path::PathBuf {
    if let Some(d) = override_dir {
        return d.join("autostart-disabled.json");
    }
    let base = std::env::var_os("XDG_STATE_HOME")
        .filter(|s| !s.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/state")))
        .unwrap_or_else(|| std::path::PathBuf::from("."));
    base.join("xiq/autostart.json")
}

/// Disabled managed commands, remembered outside settings.kdl.
fn load_disabled(override_dir: Option<&std::path::Path>) -> Vec<Vec<String>> {
    std::fs::read_to_string(state_path(override_dir))
        .ok()
        .and_then(|t| serde_json::from_str::<Vec<Vec<String>>>(&t).ok())
        .unwrap_or_default()
}

fn save_disabled(override_dir: Option<&std::path::Path>, list: &[Vec<String>]) {
    let p = state_path(override_dir);
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(&p, serde_json::to_string(list).unwrap_or_default());
}

/// Read every source's spawn-at-startup; managed = settings.kdl.
pub(super) fn refresh(app: &mut AppState) {
    let Some(dir) = app.settings_autostart.dir() else { return };
    let settings_path = dir.join("settings.kdl");
    let mut entries: Vec<Entry> = Vec::new();
    let mut managed_active: Vec<Vec<String>> = Vec::new();
    match niri_cfg::flatten_includes(&dir.join("config.kdl")) {
        Ok(flat) => {
            let settings_canon = std::fs::canonicalize(&settings_path).unwrap_or_else(|_| settings_path.clone());
            for f in &flat {
                if f.node.name != "spawn-at-startup" {
                    continue;
                }
                let cmd: Vec<String> = f.node.args.iter().filter_map(|a| a.value.as_str().map(str::to_string)).collect();
                let canon = std::fs::canonicalize(&f.source).unwrap_or_else(|_| f.source.clone());
                let managed = canon == settings_canon;
                let tag = f.source.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                if managed {
                    managed_active.push(cmd);
                } else {
                    entries.push(Entry { command: cmd, source: tag, managed: false, enabled: true });
                }
            }
            let mut managed: Vec<Entry> = managed_active.into_iter().map(|c| Entry { command: c, source: "settings.kdl".into(), managed: true, enabled: true }).collect();
            for c in load_disabled(app.settings_autostart.dir_override.as_deref()) {
                managed.push(Entry { command: c, source: "settings.kdl".into(), managed: true, enabled: false });
            }
            // Managed first, then read-only.
            managed.extend(entries);
            entries = managed;
            app.settings_autostart.message = None;
        }
        Err(e) => {
            app.settings_autostart.message = Some(format!("config: {e}"));
        }
    }
    let sel = app.settings_autostart.sel.min(entries.len().saturating_sub(1));
    app.settings_autostart.entries = entries;
    app.settings_autostart.sel = sel;
    app.settings_autostart.loaded = true;
    app.dirty_settings();
}

/// The current settings.kdl model (binds + sections) with spawns replaced.
fn settings_with_spawns(dir: &std::path::Path, spawns: Vec<Spawn>) -> Settings {
    let path = dir.join("settings.kdl");
    let existing = std::fs::read_to_string(&path).ok().and_then(|t| niri_cfg::Doc::parse(&t).ok());
    let mut s = Settings { binds: Vec::new(), spawns, sections: Vec::new() };
    if let Some(doc) = &existing {
        s.binds = doc.node("binds").map(niri_cfg::binds).unwrap_or_default();
        for name in ["input", "cursor", "blur", "window-rule", "layout"] {
            for n in doc.nodes_named(name) {
                s.sections.push(niri_cfg::section(n));
            }
        }
    }
    s
}

/// Persist managed enabled entries to settings.kdl; disabled to the state file.
fn save(app: &mut AppState) {
    let st = &app.settings_autostart;
    let Some(dir) = st.dir() else { return };
    let spawns: Vec<Spawn> = st.entries.iter().filter(|e| e.managed && e.enabled).map(|e| Spawn { command: e.command.clone() }).collect();
    let disabled: Vec<Vec<String>> = st.entries.iter().filter(|e| e.managed && !e.enabled).map(|e| e.command.clone()).collect();
    let s = settings_with_spawns(&dir, spawns);
    match niri_cfg::apply_settings(&dir, &s) {
        Ok(()) => {
            save_disabled(st.dir_override.as_deref(), &disabled);
            app.settings_autostart.message = None;
            refresh(app);
        }
        Err(e) => {
            app.settings_autostart.message = Some(e);
            app.dirty_settings();
        }
    }
}

fn commit(app: &mut AppState) {
    let Some(edit) = app.settings_autostart.edit.take() else { return };
    let words: Vec<String> = super::keybinds::split_words(&edit.command);
    if words.is_empty() {
        app.settings_autostart.message = Some("empty command".into());
        app.dirty_settings();
        return;
    }
    let st = &mut app.settings_autostart;
    match edit.idx {
        Some(i) => {
            if let Some(e) = st.entries.get_mut(i) {
                e.command = words;
            }
        }
        None => st.entries.push(Entry { command: words, source: "settings.kdl".into(), managed: true, enabled: true }),
    }
    save(app);
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    let st = &mut app.settings_autostart;
    match act {
        Act::AsSelect(k) => {
            if st.edit.is_none() {
                st.sel = (k as usize).min(st.entries.len().saturating_sub(1));
            }
        }
        Act::AsAdd => st.edit = Some(Edit { idx: None, command: String::new() }),
        Act::AsEdit => {
            if let Some(e) = st.selected().filter(|e| e.managed) {
                st.edit = Some(Edit { idx: Some(st.sel), command: join(&e.command) });
            }
        }
        Act::AsRemove => {
            if st.selected().is_some_and(|e| e.managed) {
                st.entries.remove(st.sel);
                st.sel = st.sel.min(st.entries.len().saturating_sub(1));
                save(app);
                return true;
            }
            return false;
        }
        Act::AsToggle => {
            if let Some(e) = st.entries.get_mut(st.sel).filter(|e| e.managed) {
                e.enabled = !e.enabled;
                save(app);
                return true;
            }
            return false;
        }
        Act::AsSave => {
            commit(app);
            return true;
        }
        Act::AsCancel => st.edit = None,
        Act::AsRefresh => {
            refresh(app);
            return true;
        }
        _ => return false,
    }
    app.dirty_settings();
    true
}

fn key(app: &mut AppState, k: crate::launcher::Key) -> bool {
    use crate::launcher::Key;
    let Some(edit) = &mut app.settings_autostart.edit else { return false };
    match k {
        Key::Text(t) => {
            edit.command.push_str(&t);
            true
        }
        Key::Backspace => {
            edit.command.pop();
            true
        }
        Key::BackAll => {
            edit.command.clear();
            true
        }
        Key::Enter => {
            commit(app);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        State {
            entries: vec![
                Entry { command: vec!["waybar".into()], source: "settings.kdl".into(), managed: true, enabled: true },
                Entry { command: vec!["mako".into()], source: "settings.kdl".into(), managed: true, enabled: false },
                Entry { command: vec!["swaybg".into(), "-i".into(), "x.png".into()], source: "config.kdl".into(), managed: false, enabled: true },
            ],
            sel: 0,
            edit: None,
            message: None,
            loaded: true,
            dir_override: None,
        }
    }

    #[test]
    fn only_managed_entries_are_editable() {
        let st = state();
        assert!(st.entries[0].managed && st.entries[1].managed);
        assert!(!st.entries[2].managed);
        // row_count: head + status + 3 list + controls = 6.
        assert_eq!(st.row_count(), 6);
    }

    #[test]
    fn editor_splits_and_joins_words_with_quotes() {
        let mut st = state();
        st.edit = Some(Edit { idx: Some(0), command: join(&st.entries[0].command) });
        assert_eq!(st.edit.as_ref().unwrap().command, "waybar");
        // A spaced arg survives join -> split (quote-aware), not corrupted.
        let spaced = vec!["sh".to_string(), "-c".to_string(), "echo hi".to_string()];
        let line = join(&spaced);
        assert_eq!(line, "sh -c \"echo hi\"");
        assert_eq!(super::super::keybinds::split_words(&line), spaced);
        st.edit.as_mut().unwrap().command = "foot --server".into();
        assert_eq!(super::super::keybinds::split_words(&st.edit.as_ref().unwrap().command), vec!["foot", "--server"]);
    }

    #[test]
    fn save_preserves_input_and_binds_and_records_disabled() {
        let base = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let dir = base.join("test-tmp").join(format!("t5-as-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        std::fs::write(dir.join("settings.kdl"), "input {\n    touchpad {\n        tap\n    }\n}\nbinds {\n    Mod+T { spawn \"foot\"; }\n}\n").unwrap();
        let mut app = AppState::default();
        app.settings_autostart = State { dir_override: Some(dir.clone()), loaded: true, ..Default::default() };
        app.settings_autostart.entries = vec![
            Entry { command: vec!["waybar".into()], source: "settings.kdl".into(), managed: true, enabled: true },
            Entry { command: vec!["mako".into()], source: "settings.kdl".into(), managed: true, enabled: false },
        ];
        save(&mut app);
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("spawn-at-startup \"waybar\""), "enabled managed written");
        assert!(!text.contains("mako"), "disabled managed kept out of settings.kdl");
        assert!(text.contains("tap"), "input section preserved");
        assert!(text.contains("Mod+T"), "binds preserved");
        let disabled = std::fs::read_to_string(dir.join("autostart-disabled.json")).unwrap();
        assert!(disabled.contains("mako"), "disabled remembered in state");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn row_count_grows_with_the_editor() {
        let mut st = state();
        let base = st.row_count();
        st.edit = Some(Edit::default());
        assert_eq!(st.row_count(), base + 2);
    }

    /// `XIQ_PREVIEW=/path.ppm cargo test autostart_preview -- --ignored`
    #[test]
    #[ignore]
    fn autostart_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let f = fonts();
        let v = View { autostart: state(), niri: true, page: PAGE_AUTOSTART, ..base_view() };
        render_ppm(&v, &f, &path);
    }

    fn base_view() -> View {
        View {
            mons: vec![Mon { name: "OUT-0".into(), look: 0, size: (1920, 1080), scale: 1.0, bar: Default::default(), dock_on: false, dock_edge: Edge::Bottom, dock_mode: Mode::Dodge, dock_reserve: false }],
            here: 0,
            sel: 0,
            page: PAGE_AUTOSTART,
            carry: None,
            missing: Vec::new(),
            bar_look: 0,
            idle: Default::default(),
            night: Default::default(),
            niri: true,
            xic: None,
            monitors: Default::default(),
            kb: Default::default(),
            autostart: Default::default(),
            input: Default::default(),
            effects: Default::default(),
            layout: Default::default(),
        }
    }

    fn fonts() -> FontSet {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
    }

    fn render_ppm(v: &View, f: &FontSet, path: &str) {
        let d = super::super::layout(v, None, f, &SetAnim::default(), 0);
        let h = super::super::height(v);
        let (w, hh) = (up(W, 1.0), up(h, 1.0));
        let mut fb = crate::ui::render::fb::Framebuf::new(w, hh);
        fb.view().fill(0xFF_44_50_60);
        let mut b = fb.view();
        let r = crate::ui::scene::CpuRenderer::new(f);
        let full = Rect::new(0, 0, W, h);
        r.render(&d.items[..d.page_start], &mut b.clipped(full));
        r.render(&d.items[d.page_start..], &mut b.clipped(full).clipped(Rect::new(SIDE_W, PAD + TITLE_H, W - SIDE_W, h - 2 * PAD - TITLE_H)));
        let mut out = format!("P6 {w} {hh} 255\n").into_bytes();
        for y in 0..hh {
            for x in 0..w {
                let p = fb.pixel(x, y);
                out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
        std::fs::write(path, out).unwrap();
    }
}