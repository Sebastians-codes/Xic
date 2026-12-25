//! The Input page (niri): mouse / touchpad / keyboard, focus-follows-mouse
//! and the cursor. niri merges `input` per-property at the top level, but its
//! *device subsections* (mouse / touchpad / keyboard) replace wholesale
//! between includes — so a write must carry the full subsection (effective
//! values + the user's overrides), never a partial one. The page therefore
//! drafts the whole effective `input` / `cursor` sections and writes them to
//! settings.kdl (included last), preserving every other managed node.
//!
//! The merge and the section get/set helpers are pure and unit-tested; only
//! load/apply touch the filesystem, and never in tests.

use super::*;
use crate::services::niri_cfg::{self, FlatNode, Section, Settings, Value};

const PROFILES: [&str; 2] = ["adaptive", "flat"];
const SPEEDS: [f64; 5] = [-1.0, -0.5, 0.0, 0.5, 1.0];
const SCROLL: [&str; 4] = ["two-finger", "edge", "on-button-down", "no-scroll"];
const CURSOR_SIZES: [i64; 4] = [16, 24, 32, 48];
const HIDE_MS: [i64; 4] = [0, 1000, 5000, 30000];

// ---- pure section helpers ------------------------------------------------

fn child<'a>(s: &'a Section, name: &str) -> Option<&'a Section> {
    s.children.iter().find(|c| c.name == name)
}
fn child_mut<'a>(s: &'a mut Section, name: &str) -> &'a mut Section {
    if let Some(p) = s.children.iter().position(|c| c.name == name) {
        return &mut s.children[p];
    }
    s.children.push(Section { name: name.into(), args: Vec::new(), props: Vec::new(), children: Vec::new() });
    s.children.last_mut().unwrap()
}
fn replace_child(s: &mut Section, c: Section) {
    if let Some(p) = s.children.iter().position(|x| x.name == c.name) {
        s.children[p] = c;
    } else {
        s.children.push(c);
    }
}
fn set_arg(s: &mut Section, name: &str, v: Value) {
    child_mut(s, name).args = vec![v];
}
fn get_arg(s: &Section, name: &str) -> Option<Value> {
    child(s, name).and_then(|c| c.args.first().cloned())
}
/// Presence flags (tap, natural-scroll, hide-when-typing, focus-follows-mouse):
/// niri takes NO argument — on inserts an empty child, off removes it. An
/// existing node's properties (e.g. focus-follows-mouse max-scroll-amount)
/// are left intact when on.
fn set_flag(s: &mut Section, name: &str, on: bool) {
    if on {
        if child(s, name).is_none() {
            s.children.push(Section { name: name.into(), args: Vec::new(), props: Vec::new(), children: Vec::new() });
        }
    } else {
        s.children.retain(|c| c.name != name);
    }
}
fn get_flag(s: &Section, name: &str) -> bool {
    child(s, name).is_some()
}
/// Flags whose parent merges (focus-follows-mouse, hide-when-typing): a later
/// include can enable them but never unset them, so the control is on-only.
fn set_flag_on(s: &mut Section, name: &str) {
    set_flag(s, name, true);
}
fn set_prop(s: &mut Section, key: &str, v: Value) {
    if let Some(p) = s.props.iter_mut().find(|(k, _)| k == key) {
        p.1 = v;
    } else {
        s.props.push((key.into(), v));
    }
}

fn empty(name: &str) -> Section {
    Section { name: name.into(), args: Vec::new(), props: Vec::new(), children: Vec::new() }
}

/// The effective `input` and `cursor` sections across the include chain:
/// top-level properties merge last-wins; device / child subsections replace
/// wholesale last-wins (niri's non-merging pointing-device sections).
pub fn effective(flat: &[FlatNode]) -> (Section, Section) {
    let mut input = empty("input");
    let mut cursor = empty("cursor");
    for f in flat {
        let part = niri_cfg::section(&f.node);
        match f.node.name.as_str() {
            "input" => {
                for (k, v) in part.props {
                    set_prop(&mut input, &k, v);
                }
                for c in part.children {
                    if c.name == "keyboard" {
                        // keyboard MERGES per-property (repeat-delay etc.
                        // survive); its xkb child replaces wholesale.
                        let kb = child_mut(&mut input, "keyboard");
                        for kc in c.children {
                            replace_child(kb, kc);
                        }
                        for (k, v) in c.props {
                            set_prop(kb, &k, v);
                        }
                    } else {
                        // Pointing-device subsections replace wholesale.
                        replace_child(&mut input, c);
                    }
                }
            }
            "cursor" => {
                for (k, v) in part.props {
                    set_prop(&mut cursor, &k, v);
                }
                for c in part.children {
                    replace_child(&mut cursor, c);
                }
            }
            _ => {}
        }
    }
    (input, cursor)
}

// ---- state ---------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub input: Section,
    pub cursor: Section,
    pub loaded: bool,
    pub message: Option<String>,
    /// Which xkb text field is being edited (0 = layout, 1 = options).
    pub edit: Option<u8>,
    pub text: String,
    /// Tests point this at a temp dir instead of ~/.config/niri.
    pub dir_override: Option<std::path::PathBuf>,
}

impl Default for State {
    fn default() -> Self {
        State { input: empty("input"), cursor: empty("cursor"), loaded: false, message: None, edit: None, text: String::new(), dir_override: None }
    }
}

impl State {
    fn dir(&self) -> Option<std::path::PathBuf> {
        if let Some(d) = &self.dir_override {
            return Some(d.clone());
        }
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config/niri"))
    }
    fn row_count(&self) -> u32 {
        // head + status + mouse3 + touchpad4 + keyboard2 + focus1 + cursor3 + actions1
        16 + if self.edit.is_some() { 2 } else { 0 }
    }
    fn mouse(&self) -> Section {
        child(&self.input, "mouse").cloned().unwrap_or_else(|| empty("mouse"))
    }
    fn touchpad(&self) -> Section {
        child(&self.input, "touchpad").cloned().unwrap_or_else(|| empty("touchpad"))
    }
    fn xkb(&self) -> Section {
        child(&self.input, "keyboard").and_then(|k| child(k, "xkb")).cloned().unwrap_or_else(|| empty("xkb"))
    }
}

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key, drag: super::no_drag, capture: super::no_capture };

fn measure(v: &View, _m: &Mon) -> u32 {
    v.input.row_count() * ROW_H
}

fn seg_idx<T: PartialEq>(cur: Option<T>, choices: &[T]) -> Option<usize> {
    cur.and_then(|c| choices.iter().position(|x| *x == c))
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let st = &v.input;
    let mouse = st.mouse();
    let touch = st.touchpad();
    let xkb = st.xkb();

    let y = c.y;
    c.button(c.x1 - 84, c.mid(y), 84, SEG_H, "Refresh", Act::Input(14, 0));
    c.label(y, "Devices", "mouse, touchpad, keyboard");
    c.y += ROW_I;
    let y = c.y;
    if let Some(m) = &st.message {
        if let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) {
            c.text(r, m, N::quiet_ink(N::accent()), 11.0, 0.0, HAlign::Left);
        }
    }
    c.y += ROW_I;

    // mouse
    let y = c.y;
    c.label(y, "Mouse accel", "pointer acceleration profile");
    let labels: Vec<String> = PROFILES.iter().map(|s| s.to_string()).collect();
    let on = seg_idx(get_arg(&mouse, "accel-profile").and_then(|v| v.as_str().map(str::to_string)), &PROFILES.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    c.seg(c.x1 - 96 * 2, c.mid(y), 96, &labels, on, &|k| Act::Input(0, k as u8));
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Mouse speed", "acceleration speed");
    let labels: Vec<String> = SPEEDS.iter().map(|s| format!("{s}")).collect();
    let on = seg_idx(get_arg(&mouse, "accel-speed").and_then(|v| v.as_f64()), &SPEEDS);
    c.seg(c.x1 - 56 * SPEEDS.len() as u32, c.mid(y), 56, &labels, on, &|k| Act::Input(1, k as u8));
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Mouse natural scroll", "reverse scroll direction");
    c.switch(c.x1 - 46, y, get_flag(&mouse, "natural-scroll"), Act::Input(2, 0).target());
    c.y += ROW_I;

    // touchpad
    let y = c.y;
    c.label(y, "Touchpad tap", "tap to click");
    c.switch(c.x1 - 46, y, get_flag(&touch, "tap"), Act::Input(3, 0).target());
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Touchpad natural scroll", "reverse scroll direction");
    c.switch(c.x1 - 46, y, get_flag(&touch, "natural-scroll"), Act::Input(4, 0).target());
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Scroll method", "scroll gesture");
    let labels: Vec<String> = SCROLL.iter().map(|s| s.to_string()).collect();
    let on = seg_idx(get_arg(&touch, "scroll-method").and_then(|v| v.as_str().map(str::to_string)), &SCROLL.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    c.seg(c.x1 - 100 * SCROLL.len() as u32, c.mid(y), 100, &labels, on, &|k| Act::Input(5, k as u8));
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Touchpad accel", "pointer acceleration profile");
    let labels: Vec<String> = PROFILES.iter().map(|s| s.to_string()).collect();
    let on = seg_idx(get_arg(&touch, "accel-profile").and_then(|v| v.as_str().map(str::to_string)), &PROFILES.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    c.seg(c.x1 - 96 * 2, c.mid(y), 96, &labels, on, &|k| Act::Input(6, k as u8));
    c.y += ROW_I;

    // keyboard (xkb text fields)
    let y = c.y;
    c.label(y, "Keyboard layout", "xkb layout");
    c.field(c.x1 - 200, c.mid(y), 200, get_arg(&xkb, "layout").and_then(|v| v.as_str().map(str::to_string)).as_deref().unwrap_or(""), "us", st.edit == Some(0), Act::Input(11, 0));
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Keyboard options", "xkb options");
    c.field(c.x1 - 200, c.mid(y), 200, get_arg(&xkb, "options").and_then(|v| v.as_str().map(str::to_string)).as_deref().unwrap_or(""), "compose:ralt", st.edit == Some(1), Act::Input(12, 0));
    c.y += ROW_I;

    // focus
    let y = c.y;
    let ffm = get_flag(&st.input, "focus-follows-mouse");
    c.label(y, "Focus follows mouse", if ffm { "on; an include can't unset it" } else { "focus the window under the pointer" });
    c.switch_if(c.x1 - 46, y, ffm, Act::Input(7, 0).target(), !ffm);
    c.y += ROW_I;

    // cursor
    let y = c.y;
    c.label(y, "Cursor size", "xcursor size in px");
    let labels: Vec<String> = CURSOR_SIZES.iter().map(|s| s.to_string()).collect();
    let on = seg_idx(get_arg(&st.cursor, "xcursor-size").and_then(|v| v.as_i64()), &CURSOR_SIZES);
    c.seg(c.x1 - 56 * CURSOR_SIZES.len() as u32, c.mid(y), 56, &labels, on, &|k| Act::Input(8, k as u8));
    c.y += ROW_I;
    let y = c.y;
    let hwt = get_flag(&st.cursor, "hide-when-typing");
    c.label(y, "Hide when typing", if hwt { "on; an include can't unset it" } else { "hide the cursor while typing" });
    c.switch_if(c.x1 - 46, y, hwt, Act::Input(9, 0).target(), !hwt);
    c.y += ROW_I;
    let y = c.y;
    c.label(y, "Hide after inactive", "ms of inactivity before hiding (0 = never)");
    let labels: Vec<String> = HIDE_MS.iter().map(|s| if *s == 0 { "Never".to_string() } else { format!("{s}") }).collect();
    let on = seg_idx(get_arg(&st.cursor, "hide-after-inactive-ms").and_then(|v| v.as_i64()), &HIDE_MS);
    c.seg(c.x1 - 72 * HIDE_MS.len() as u32, c.mid(y), 72, &labels, on, &|k| Act::Input(10, k as u8));
    c.y += ROW_I;

    if let Some(field) = st.edit {
        let y = c.y;
        c.label(y, if field == 0 { "Edit layout" } else { "Edit options" }, "type, then Save");
        c.y += ROW_I;
        let y = c.y;
        let bw = 84;
        c.field(c.x0, c.mid(y), c.x1 - c.x0 - 2 * bw - 16, &st.text, "", true, Act::Input(15, 0));
        c.button(c.x1 - 2 * bw - 8, c.mid(y), bw, SEG_H, "Save", Act::Input(15, 0));
        c.button(c.x1 - bw, c.mid(y), bw, SEG_H, "Cancel", Act::Input(16, 0));
        c.y += ROW_I;
    }

    let y = c.y;
    c.button(c.x1 - 84, c.mid(y), 84, SEG_H, "Apply", Act::Input(13, 0));
    c.label(y, "Input & cursor", "Apply writes settings.kdl");
    c.y += ROW_I;
}

// ------------------------------------------------------------------ glue --

pub(super) fn refresh(app: &mut AppState) {
    let Some(dir) = app.settings_input.dir() else { return };
    match niri_cfg::flatten_includes(&dir.join("config.kdl")) {
        Ok(flat) => {
            let (input, cursor) = effective(&flat);
            app.settings_input.input = input;
            app.settings_input.cursor = cursor;
            app.settings_input.message = None;
        }
        Err(e) => app.settings_input.message = Some(format!("config: {e}")),
    }
    app.settings_input.loaded = true;
    app.dirty_settings();
}

/// Write the drafted input + cursor sections, preserving binds / spawns /
/// other sections already in settings.kdl.
fn apply(app: &mut AppState) {
    let Some(dir) = app.settings_input.dir() else { return };
    let path = dir.join("settings.kdl");
    let existing = std::fs::read_to_string(&path).ok().and_then(|t| niri_cfg::Doc::parse(&t).ok());
    let mut s = Settings { binds: Vec::new(), spawns: Vec::new(), sections: vec![app.settings_input.input.clone(), app.settings_input.cursor.clone()] };
    if let Some(doc) = &existing {
        s.binds = doc.node("binds").map(niri_cfg::binds).unwrap_or_default();
        s.spawns = niri_cfg::spawns(doc);
        for name in ["blur", "window-rule", "layout"] {
            for n in doc.nodes_named(name) {
                s.sections.push(niri_cfg::section(n));
            }
        }
    }
    match niri_cfg::apply_settings(&dir, &s) {
        Ok(()) => {
            app.settings_input.message = None;
            refresh(app);
        }
        Err(e) => {
            app.settings_input.message = Some(e);
            app.dirty_settings();
        }
    }
}

fn commit_text(app: &mut AppState) {
    let Some(field) = app.settings_input.edit.take() else { return };
    let text = std::mem::take(&mut app.settings_input.text);
    let st = &mut app.settings_input;
    let kb = child_mut(&mut st.input, "keyboard");
    let xkb = child_mut(kb, "xkb");
    let key = if field == 0 { "layout" } else { "options" };
    if text.is_empty() {
        xkb.children.retain(|c| c.name != key);
    } else {
        set_arg(xkb, key, Value::Str(text));
    }
    app.dirty_settings();
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    let Act::Input(ctrl, val) = act else { return false };
    let st = &mut app.settings_input;
    match ctrl {
        0 => set_arg(child_mut(&mut st.input, "mouse"), "accel-profile", Value::Str(PROFILES[val as usize % 2].into())),
        1 => set_arg(child_mut(&mut st.input, "mouse"), "accel-speed", Value::Float(SPEEDS[val as usize % SPEEDS.len()])),
        2 => {
            let m = child_mut(&mut st.input, "mouse");
            let on = !get_flag(m, "natural-scroll");
            set_flag(m, "natural-scroll", on);
        }
        3 => {
            let t = child_mut(&mut st.input, "touchpad");
            let on = !get_flag(t, "tap");
            set_flag(t, "tap", on);
        }
        4 => {
            let t = child_mut(&mut st.input, "touchpad");
            let on = !get_flag(t, "natural-scroll");
            set_flag(t, "natural-scroll", on);
        }
        5 => set_arg(child_mut(&mut st.input, "touchpad"), "scroll-method", Value::Str(SCROLL[val as usize % SCROLL.len()].into())),
        6 => set_arg(child_mut(&mut st.input, "touchpad"), "accel-profile", Value::Str(PROFILES[val as usize % 2].into())),
        7 => set_flag_on(&mut st.input, "focus-follows-mouse"),
        8 => set_arg(&mut st.cursor, "xcursor-size", Value::Int(CURSOR_SIZES[val as usize % CURSOR_SIZES.len()])),
        9 => set_flag_on(&mut st.cursor, "hide-when-typing"),
        10 => set_arg(&mut st.cursor, "hide-after-inactive-ms", Value::Int(HIDE_MS[val as usize % HIDE_MS.len()])),
        11 | 12 => {
            let xkb = st.xkb();
            let key = if ctrl == 11 { "layout" } else { "options" };
            st.text = get_arg(&xkb, key).and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
            st.edit = Some(ctrl - 11);
        }
        13 => {
            apply(app);
            return true;
        }
        14 => {
            refresh(app);
            return true;
        }
        15 => {
            commit_text(app);
            return true;
        }
        16 => st.edit = None,
        _ => return false,
    }
    app.dirty_settings();
    true
}

fn key(app: &mut AppState, k: crate::launcher::Key) -> bool {
    use crate::launcher::Key;
    if app.settings_input.edit.is_none() {
        return false;
    }
    match k {
        Key::Text(t) => {
            app.settings_input.text.push_str(&t);
            true
        }
        Key::Backspace => {
            app.settings_input.text.pop();
            true
        }
        Key::BackAll => {
            app.settings_input.text.clear();
            true
        }
        Key::Enter => {
            commit_text(app);
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::niri_cfg::Doc;

    fn flat(srcs: &[&str]) -> Vec<FlatNode> {
        srcs
            .iter()
            .enumerate()
            .flat_map(|(i, s)| {
                let doc = Doc::parse(s).unwrap();
                doc.nodes.into_iter().map(move |n| FlatNode { source: std::path::PathBuf::from(format!("f{i}.kdl")), node: n })
            })
            .collect()
    }

    #[test]
    fn device_subsections_replace_wholesale_but_props_merge() {
        let f = flat(&[
            "input { mouse { accel-speed 0.5; natural-scroll; } focus-follows-mouse; }",
            "input { mouse { accel-profile \"flat\"; } }",
        ]);
        let (input, _) = effective(&f);
        let m = child(&input, "mouse").unwrap();
        // The later mouse subsection REPLACES the earlier: accel-speed and
        // natural-scroll are gone, only accel-profile remains.
        assert_eq!(get_arg(m, "accel-profile").and_then(|v| v.as_str().map(str::to_string)).as_deref(), Some("flat"));
        assert!(get_arg(m, "accel-speed").is_none());
        assert!(!get_flag(m, "natural-scroll"));
        // Top-level flag merged from the first file survives.
        assert!(get_flag(&input, "focus-follows-mouse"));
    }

    #[test]
    fn keyboard_merges_per_property_but_xkb_replaces() {
        let f = flat(&[
            "input { keyboard { repeat-delay 400; xkb { layout \"us\"; } } }",
            "input { keyboard { xkb { options \"caps:escape\"; } } }",
        ]);
        let (input, _) = effective(&f);
        let kb = child(&input, "keyboard").unwrap();
        // repeat-delay from the first file survives the second keyboard node.
        assert_eq!(get_arg(kb, "repeat-delay").and_then(|v| v.as_i64()), Some(400));
        // xkb replaces wholesale: the later xkb has only options.
        let xkb = child(kb, "xkb").unwrap();
        assert_eq!(get_arg(xkb, "options").and_then(|v| v.as_str().map(str::to_string)).as_deref(), Some("caps:escape"));
        assert!(get_arg(xkb, "layout").is_none());
    }

    #[test]
    fn cursor_props_merge_last_wins() {
        let f = flat(&["cursor { xcursor-size 24; hide-when-typing; }", "cursor { xcursor-size 32; }"]);
        let (_, cursor) = effective(&f);
        assert_eq!(get_arg(&cursor, "xcursor-size").and_then(|v| v.as_i64()), Some(32));
        assert!(get_flag(&cursor, "hide-when-typing"));
    }

    #[test]
    fn setters_round_trip_through_a_draft() {
        let mut input = empty("input");
        set_arg(child_mut(&mut input, "mouse"), "accel-profile", Value::Str("flat".into()));
        set_flag(child_mut(&mut input, "touchpad"), "tap", true);
        set_flag(&mut input, "focus-follows-mouse", true);
        let kb = child_mut(&mut input, "keyboard");
        set_arg(child_mut(kb, "xkb"), "layout", Value::Str("de".into()));
        assert_eq!(get_arg(child(&input, "mouse").unwrap(), "accel-profile").and_then(|v| v.as_str().map(str::to_string)).as_deref(), Some("flat"));
        assert!(get_flag(child(&input, "touchpad").unwrap(), "tap"));
        assert!(get_flag(&input, "focus-follows-mouse"));
        let xkb = child(child(&input, "keyboard").unwrap(), "xkb").unwrap();
        assert_eq!(get_arg(xkb, "layout").and_then(|v| v.as_str().map(str::to_string)).as_deref(), Some("de"));
        // Presence flags carry no argument; toggling off removes the node.
        set_flag(child_mut(&mut input, "touchpad"), "tap", false);
        assert!(!get_flag(child(&input, "touchpad").unwrap(), "tap"));
        // A rendered draft parses back (full subsections, valid niri shape).
        let sec = niri_cfg::Settings { binds: Vec::new(), spawns: Vec::new(), sections: vec![input] };
        let text = niri_cfg::render_settings(&sec);
        assert!(Doc::parse(&text).is_ok());
        assert!(!text.contains("tap true") && !text.contains("tap false"), "presence flags take no argument");
    }

    /// The rendered draft must pass `niri validate` (read-only), not just KDL
    /// parse: presence flags and xkb child-args are the shapes niri accepts.
    #[test]
    fn rendered_input_and_cursor_pass_niri_validate() {
        let base = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let dir = base.join("test-tmp").join(format!("t5-input-val-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut input = empty("input");
        set_flag(child_mut(&mut input, "mouse"), "natural-scroll", true);
        set_arg(child_mut(&mut input, "mouse"), "accel-profile", Value::Str("flat".into()));
        set_flag(child_mut(&mut input, "touchpad"), "tap", true);
        set_flag(child_mut(&mut input, "touchpad"), "natural-scroll", true);
        set_arg(child_mut(&mut input, "touchpad"), "scroll-method", Value::Str("two-finger".into()));
        set_flag(&mut input, "focus-follows-mouse", true);
        let kb = child_mut(&mut input, "keyboard");
        set_arg(child_mut(kb, "xkb"), "layout", Value::Str("us,se".into()));
        set_arg(child_mut(kb, "xkb"), "options", Value::Str("caps:escape".into()));
        let mut cursor = empty("cursor");
        set_arg(&mut cursor, "xcursor-size", Value::Int(24));
        set_flag(&mut cursor, "hide-when-typing", true);
        set_arg(&mut cursor, "hide-after-inactive-ms", Value::Int(5000));
        let s = niri_cfg::Settings { binds: Vec::new(), spawns: Vec::new(), sections: vec![input, cursor] };
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        std::fs::write(dir.join("settings.kdl"), niri_cfg::render_settings(&s)).unwrap();
        let res = niri_cfg::validate(&dir.join("config.kdl"));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(res.is_ok(), "niri validate: {:?}", res.err());
    }

    /// Apply writes settings.kdl and preserves other pages' managed nodes.
    #[test]
    fn apply_preserves_autostart_spawns_and_binds() {
        let base = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let dir = base.join("test-tmp").join(format!("t5-input-save-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        std::fs::write(dir.join("settings.kdl"), "spawn-at-startup \"waybar\";\nbinds {\n    Mod+T { spawn \"foot\"; }\n}\n").unwrap();
        let mut app = AppState::default();
        app.settings_input = State { dir_override: Some(dir.clone()), loaded: true, ..Default::default() };
        set_flag(child_mut(&mut app.settings_input.input, "touchpad"), "tap", true);
        assert!(press(&mut app, Act::Input(13, 0), 0, "A"));
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("spawn-at-startup \"waybar\""), "autostart preserved");
        assert!(text.contains("Mod+T"), "binds preserved");
        assert!(text.contains("tap"), "input written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn row_count_grows_with_the_editor() {
        let mut st = State::default();
        let base = st.row_count();
        st.edit = Some(0);
        assert_eq!(st.row_count(), base + 2);
    }

    /// `XIQ_PREVIEW=/path.ppm cargo test input_preview -- --ignored`
    #[test]
    #[ignore]
    fn input_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let f = flat(&[
            "input { keyboard { xkb { layout \"us\"; } } mouse { accel-speed 0.5; } touchpad { tap; natural-scroll; } focus-follows-mouse; }",
            "cursor { xcursor-size 24; hide-when-typing; }",
        ]);
        let (input, cursor) = effective(&f);
        let st = State { input, cursor, loaded: true, message: None, edit: None, text: String::new(), dir_override: None };
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        let fonts = FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS));
        let v = View {
            mons: vec![Mon { name: "OUT-0".into(), look: 0, size: (1920, 1080), scale: 1.0, bar: Default::default(), dock_on: false, dock_edge: Edge::Bottom, dock_mode: Mode::Dodge, dock_reserve: false }],
            here: 0,
            sel: 0,
            page: PAGE_INPUT,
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
            input: st,
            effects: Default::default(),
            layout: Default::default(),
        };
        let d = super::super::layout(&v, None, &fonts, &SetAnim::default(), 0);
        let h = super::super::height(&v);
        let (w, hh) = (up(W, 1.0), up(h, 1.0));
        let mut fb = crate::ui::render::fb::Framebuf::new(w, hh);
        fb.view().fill(0xFF_44_50_60);
        let mut b = fb.view();
        let r = crate::ui::scene::CpuRenderer::new(&fonts);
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