//! The Keybinds page (T4): the merged bind list with sources and search,
//! add / edit / delete, live key capture, an action picker with bind options,
//! and conflict detection. Overrides go to the managed settings.kdl include
//! (later binds win); config.kdl's own binds are never edited.
//!
//! Display data rides in [`View::kb`] (a snapshot of [`State`]); presses mutate
//! `AppState::keybinds` and the next render rebuilds the snapshot. The pure
//! merge / search / conflict / override logic lives in
//! [`crate::services::niri_binds`]; deleting a config bind writes a no-op
//! override (niri has no unbind), deleting a managed one removes it.

use super::*;
use crate::launcher::Key;
use crate::services::niri_binds::{self, ArgKind, BindEntry, ACTIONS};
use crate::services::niri_cfg::{Bind, BindAction, Value};

pub(super) const PAGE: PageMod = PageMod { measure, layout, press, key, drag: super::no_drag, capture };

/// Rows the edit form draws.
const EDIT_ROWS: u32 = 9;
/// Rows above the list (search + status).
const LIST_HEAD: u32 = 2;

/// Which text field the keyboard edits.
const FIELD_SEARCH: u8 = 0;
const FIELD_COMMAND: u8 = 1;
const FIELD_ARG: u8 = 2;
const FIELD_COOLDOWN: u8 = 3;

/// The page's mutable state (cloned into `View::kb` for layout).
#[derive(Clone, Debug, PartialEq, Default)]
pub(in crate::app) struct State {
    /// Loaded the list from disk yet.
    pub loaded: bool,
    pub entries: Vec<BindEntry>,
    pub managed: Vec<Bind>,
    pub query: String,
    pub edit: Option<Edit>,
    pub capturing: bool,
    pub message: Option<String>,
    pub field: u8,
    /// Tests point this at a temp dir instead of ~/.config/niri.
    pub dir_override: Option<std::path::PathBuf>,
}

/// The add/edit form.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::app) struct Edit {
    pub key: String,
    /// Index into [`ACTIONS`].
    pub action: usize,
    /// spawn / spawn-sh command line.
    pub command: String,
    /// A single string argument (workspace, layout, size …).
    pub arg: String,
    pub repeat: bool,
    pub cooldown: String,
    pub allow_locked: bool,
    /// The key being edited (None when adding).
    pub original: Option<String>,
    /// Trailing actions of a multi-action bind, preserved across an edit (the
    /// form edits the first action only).
    pub extra: Vec<BindAction>,
}

impl State {
    /// The niri config dir (test override, else ~/.config/niri).
    fn dir(&self) -> Option<std::path::PathBuf> {
        if let Some(d) = &self.dir_override {
            return Some(d.clone());
        }
        std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".config/niri"))
    }

    /// Load the merged list and the managed overrides once.
    pub(super) fn ensure_loaded(&mut self) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        let Some(dir) = self.dir() else { return };
        match niri_binds::list(&dir) {
            Ok(e) => self.entries = e,
            Err(e) => self.message = Some(format!("read config: {e}")),
        }
        match niri_binds::managed_binds(&dir) {
            Ok(m) => self.managed = m,
            Err(e) => self.message = Some(format!("read settings.kdl: {e}")),
        }
    }

    fn reload(&mut self) {
        self.loaded = false;
        self.ensure_loaded();
    }

    /// Indices of the entries matching the search, in list order.
    pub fn filtered(&self) -> Vec<usize> {
        niri_binds::filter(&self.entries, &self.query)
    }

    /// Rows the page draws (for `measure`).
    pub fn row_count(&self) -> u32 {
        if self.edit.is_some() {
            EDIT_ROWS
        } else {
            LIST_HEAD + self.filtered().len() as u32
        }
    }
}

fn measure(v: &View, _m: &Mon) -> u32 {
    v.kb.row_count() * ROW_H
}

// ------------------------------------------------------------------ layout --

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let kb = &v.kb;
    if let Some(edit) = &kb.edit {
        layout_edit(c, kb, edit);
    } else {
        layout_list(c, kb);
    }
}

fn layout_list(c: &mut Ctx, kb: &State) {
    // Search field + Add button.
    let y = c.y;
    let add_w = 72;
    field(c, c.x0, c.mid(y), c.x1 - c.x0 - add_w - 8, &kb.query, "Search binds…", kb.field == FIELD_SEARCH, Act::KbField(FIELD_SEARCH));
    c.button(c.x1 - add_w, c.mid(y), add_w, SEG_H, "Add", Act::KbAdd);
    c.y += ROW_I;
    // Status line.
    let y = c.y;
    if let Some(msg) = &kb.message {
        if let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) {
            c.text(r, msg, N::quiet_ink(N::accent()), 11.0, 0.0, HAlign::Left);
        }
    }
    c.y += ROW_I;
    // The filtered list.
    for (pos, idx) in kb.filtered().iter().enumerate() {
        let e = &kb.entries[*idx];
        let y = c.y;
        let tag = if e.disabled { "off".to_string() } else if e.managed { "xiq".to_string() } else { e.source.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default() };
        list_row(c, y, &e.bind.key, &e.summary(), &tag, e.disabled, Act::KbSelect(pos as u8));
        c.y += ROW_I;
    }
}

fn layout_edit(c: &mut Ctx, kb: &State, e: &Edit) {
    let spec = &ACTIONS[e.action.min(ACTIONS.len() - 1)];
    // Key + Record.
    let y = c.y;
    c.label(y, "Key", if kb.capturing { "press the combo… (Esc cancels)" } else { "the hotkey" });
    let rec_w = 96;
    let shown = if e.key.is_empty() { "(none)" } else { &e.key };
    field(c, c.x1 - 220 - rec_w - 8, c.mid(y), 220, shown, "", false, Act::KbRecord);
    c.button(c.x1 - rec_w, c.mid(y), rec_w, SEG_H, if kb.capturing { "…" } else { "Record" }, Act::KbRecord);
    c.y += ROW_I;
    // Action picker (cycle the catalog).
    let y = c.y;
    c.label(y, "Action", spec.desc);
    let nav_w = 32;
    let name_w = 200;
    let nx = c.x1 - name_w - 2 * nav_w - 8;
    c.button(nx, c.mid(y), nav_w, SEG_H, "<", Act::KbAction(e.action.saturating_sub(1) as u8));
    if let Some(r) = c.vr(nx + nav_w + 4, c.mid(y), name_w, SEG_H) {
        c.text(r, spec.name, N::fg(), 12.0, 0.0, HAlign::Center);
    }
    c.button(nx + nav_w + 4 + name_w + 4, c.mid(y), nav_w, SEG_H, ">", Act::KbAction((e.action + 1).min(ACTIONS.len() - 1) as u8));
    c.y += ROW_I;
    // Command / argument field.
    let y = c.y;
    match spec.args {
        ArgKind::Command | ArgKind::Shell => {
            c.label(y, "Command", if spec.args == ArgKind::Shell { "one shell string" } else { "program and args" });
            field(c, c.x0 + 120, c.mid(y), c.x1 - c.x0 - 120, &e.command, "command…", kb.field == FIELD_COMMAND, Act::KbField(FIELD_COMMAND));
        }
        ArgKind::Text => {
            c.label(y, "Argument", "name / index / size");
            field(c, c.x0 + 120, c.mid(y), c.x1 - c.x0 - 120, &e.arg, "argument…", kb.field == FIELD_ARG, Act::KbField(FIELD_ARG));
        }
        ArgKind::None => {
            c.label(y, "Argument", "this action takes none");
        }
    }
    c.y += ROW_I;
    // Options: repeat.
    let y = c.y;
    c.label(y, "Repeat", "fire again while held");
    c.switch(c.x1 - 46, c.mid(y), e.repeat, Act::KbRepeat.target());
    c.y += ROW_I;
    // Options: allow when locked (spawn only).
    let y = c.y;
    let spawnish = matches!(spec.args, ArgKind::Command | ArgKind::Shell);
    c.label(y, "When locked", if spawnish { "works on the lock screen" } else { "spawn binds only" });
    c.switch_if(c.x1 - 46, c.mid(y), e.allow_locked, Act::KbLocked.target(), spawnish);
    c.y += ROW_I;
    // Cooldown.
    let y = c.y;
    c.label(y, "Cooldown", "ms between fires (0 = none)");
    field(c, c.x1 - 160, c.mid(y), 120, &e.cooldown, "0", kb.field == FIELD_COOLDOWN, Act::KbField(FIELD_COOLDOWN));
    c.y += ROW_I;
    // Conflict note.
    let y = c.y;
    if let Some(note) = conflict_note(kb, e) {
        if let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) {
            c.text(r, &note, N::quiet_ink(N::accent()), 11.0, 0.0, HAlign::Left);
        }
    }
    c.y += ROW_I;
    // Save / Delete / Cancel.
    let y = c.y;
    let bw = 96;
    c.button(c.x0, c.mid(y), bw, SEG_H, "Save", Act::KbSave);
    c.button(c.x0 + bw + 8, c.mid(y), bw, SEG_H, "Delete", Act::KbDelete);
    c.button(c.x1 - bw, c.mid(y), bw, SEG_H, "Cancel", Act::KbCancel);
    c.y += ROW_I;
    // Status.
    let y = c.y;
    if let Some(msg) = &kb.message {
        if let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) {
            c.text(r, msg, N::quiet_ink(N::accent()), 11.0, 0.0, HAlign::Left);
        }
    }
    c.y += ROW_I;
}

/// A conflict warning for the edit form, if the key clashes with another bind.
fn conflict_note(kb: &State, e: &Edit) -> Option<String> {
    if e.key.is_empty() {
        return None;
    }
    let hit = niri_binds::conflict(&kb.entries, &e.key)?;
    // Editing a bind keeping its own key is not a conflict.
    if e.original.as_deref().is_some_and(|o| niri_binds::normalize_key(o) == niri_binds::normalize_key(&hit.bind.key)) {
        return None;
    }
    Some(format!("Conflicts with {} ({})", hit.bind.key, hit.source.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()))
}

/// A text field: panel + text + a press target that focuses it.
fn field(c: &mut Ctx, x: u32, y: i32, w: u32, text: &str, placeholder: &str, focused: bool, act: Act) {
    let Some(r) = c.vr(x, y, w, SEG_H) else { return };
    let bg = if focused { N::sel_tint() } else { N::hover_tint() };
    c.items.push(Item::Panel { rect: r, style: Style::default().bg(bg).radius((SEG_H / 2) as f32), tag: None });
    let empty = text.is_empty();
    let shown = if empty { placeholder } else { text };
    c.text(r, shown, if empty { N::dim() } else { N::fg() }, 12.0, 0.0, HAlign::Left);
    let hy = r.y.max(c.vp.y);
    let hb = r.bottom().min(c.vp.bottom());
    let hr = Rect::new(r.x, hy, r.w, hb.saturating_sub(hy));
    let t = act.target();
    c.hits.push(Hit { area: hr, track: hr, target: t });
}

/// One bind row: key, action summary, source tag; the whole row is a target.
fn list_row(c: &mut Ctx, y: i32, key: &str, summary: &str, tag: &str, disabled: bool, act: Act) {
    let Some(r) = c.vr(c.x0, y, c.x1 - c.x0, ROW_H) else { return };
    let t = act.target();
    if c.hover == Some(t) {
        c.items.push(Item::Panel { rect: r, style: Style::default().bg(N::hover_tint()).radius(10.0), tag: None });
    }
    let col = if disabled { N::dim() } else { N::fg() };
    if let Some(kr) = c.vr(c.x0 + 8, y, 200, ROW_H / 2 + 4) {
        c.text(kr, key, col, 13.0, 0.0, HAlign::Left);
    }
    if let Some(sr) = c.vr(c.x0 + 8, y + ROW_H as i32 / 2, c.x1 - c.x0 - 70, ROW_H / 2 - 4) {
        c.text(sr, summary, N::dim(), 11.0, 0.0, HAlign::Left);
    }
    if let Some(tr) = c.vr(c.x1 - 62, y, 54, ROW_H) {
        c.text(tr, tag, N::dim(), 10.0, 0.0, HAlign::Right);
    }
    let hy = r.y.max(c.vp.y);
    let hb = r.bottom().min(c.vp.bottom());
    let hr = Rect::new(r.x, hy, r.w, hb.saturating_sub(hy));
    c.hits.push(Hit { area: hr, track: hr, target: t });
}

// ------------------------------------------------------------------- press --

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    app.keybinds.ensure_loaded();
    match act {
        Act::KbAdd => {
            app.keybinds.edit = Some(Edit { key: String::new(), action: 0, command: String::new(), arg: String::new(), repeat: true, cooldown: String::new(), allow_locked: false, original: None, extra: vec![] });
            app.keybinds.field = FIELD_COMMAND;
            app.keybinds.message = None;
        }
        Act::KbSelect(pos) => {
            let idx = app.keybinds.filtered().get(pos as usize).copied();
            let Some(idx) = idx else { return false };
            let e = app.keybinds.entries[idx].clone();
            app.keybinds.edit = Some(bind_to_edit(&e.bind));
            app.keybinds.field = FIELD_COMMAND;
            app.keybinds.message = None;
        }
        Act::KbRecord => {
            app.settings_capture_keys(true);
        }
        Act::KbAction(a) => {
            if let Some(e) = &mut app.keybinds.edit {
                e.action = (a as usize).min(ACTIONS.len() - 1);
            }
        }
        Act::KbField(f) => app.keybinds.field = f,
        Act::KbRepeat => {
            if let Some(e) = &mut app.keybinds.edit {
                e.repeat = !e.repeat;
            }
        }
        Act::KbLocked => {
            if let Some(e) = &mut app.keybinds.edit {
                e.allow_locked = !e.allow_locked;
            }
        }
        Act::KbCancel => {
            app.keybinds.edit = None;
            app.keybinds.message = None;
            app.settings_capture_keys(false);
        }
        Act::KbSave => return save(app),
        Act::KbDelete => return delete(app),
        _ => return false,
    }
    true
}

/// Save the edit form to settings.kdl (validated). Returns whether handled.
fn save(app: &mut AppState) -> bool {
    let Some(e) = app.keybinds.edit.clone() else { return false };
    if e.key.trim().is_empty() {
        app.keybinds.message = Some("Record a key first.".to_string());
        return true;
    }
    let bind = edit_to_bind(&e);
    let new_managed = niri_binds::apply_save(&app.keybinds.managed, &app.keybinds.entries, e.original.as_deref(), bind);
    let Some(dir) = app.keybinds.dir() else { return false };
    match niri_binds::write(&dir, &new_managed) {
        Ok(()) => {
            app.keybinds.managed = new_managed;
            app.keybinds.reload();
            app.keybinds.edit = None;
            app.keybinds.message = Some("Saved.".to_string());
        }
        Err(err) => app.keybinds.message = Some(err),
    }
    true
}

/// Delete the bind being edited: managed removed, config bind disabled.
fn delete(app: &mut AppState) -> bool {
    let Some(e) = app.keybinds.edit.clone() else { return false };
    let key = e.original.clone().unwrap_or_else(|| e.key.clone());
    if key.is_empty() {
        app.keybinds.edit = None;
        return true;
    }
    let new_managed = niri_binds::apply_delete(&app.keybinds.managed, &app.keybinds.entries, &key);
    let Some(dir) = app.keybinds.dir() else { return false };
    match niri_binds::write(&dir, &new_managed) {
        Ok(()) => {
            app.keybinds.managed = new_managed;
            app.keybinds.reload();
            app.keybinds.edit = None;
            app.keybinds.message = Some("Deleted.".to_string());
        }
        Err(err) => app.keybinds.message = Some(err),
    }
    true
}

// --------------------------------------------------------------------- key --

fn key(app: &mut AppState, k: Key) -> bool {
    if app.settings_capture == Some(PAGE_KEYBINDS) {
        return false; // combos arrive through `capture`, not here
    }
    // Which field the keyboard edits.
    let editing = app.keybinds.edit.is_some();
    let field = if editing { app.keybinds.field } else { FIELD_SEARCH };
    let text: &mut String = match field {
        FIELD_SEARCH => &mut app.keybinds.query,
        FIELD_COMMAND => match &mut app.keybinds.edit {
            Some(e) => &mut e.command,
            None => return false,
        },
        FIELD_ARG => match &mut app.keybinds.edit {
            Some(e) => &mut e.arg,
            None => return false,
        },
        FIELD_COOLDOWN => match &mut app.keybinds.edit {
            Some(e) => &mut e.cooldown,
            None => return false,
        },
        _ => return false,
    };
    match k {
        Key::Text(t) => {
            text.push_str(&t);
            true
        }
        Key::Backspace => {
            text.pop();
            true
        }
        Key::BackAll => {
            text.clear();
            true
        }
        _ => false,
    }
}

fn capture(app: &mut AppState, combo: String) -> bool {
    if let Some(e) = &mut app.keybinds.edit {
        e.key = combo;
    }
    true
}

// --------------------------------------------------------- bind <-> edit ----

/// Populate the edit form from an existing bind.
fn bind_to_edit(b: &Bind) -> Edit {
    let a = b.actions.first();
    let action = a.and_then(|a| niri_binds::action_index(&a.name)).unwrap_or(0);
    let spec = &ACTIONS[action];
    let strs: Vec<String> = a.map(|a| a.args.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
    let (command, arg) = match spec.args {
        ArgKind::Command => (join_words(&strs), String::new()),
        ArgKind::Shell => (strs.first().cloned().unwrap_or_default(), String::new()),
        ArgKind::Text => (String::new(), strs.first().cloned().unwrap_or_default()),
        ArgKind::None => (String::new(), String::new()),
    };
    let prop = |k: &str| b.props.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.clone());
    Edit {
        key: b.key.clone(),
        action,
        command,
        arg,
        repeat: prop("repeat").and_then(|v| v.as_bool()) != Some(false),
        cooldown: prop("cooldown-ms").and_then(|v| v.as_i64()).map(|n| n.to_string()).unwrap_or_default(),
        allow_locked: prop("allow-when-locked").and_then(|v| v.as_bool()) == Some(true),
        original: Some(b.key.clone()),
        extra: b.actions.get(1..).map(|s| s.to_vec()).unwrap_or_default(),
    }
}

/// Build a bind from the edit form.
fn edit_to_bind(e: &Edit) -> Bind {
    let spec = &ACTIONS[e.action.min(ACTIONS.len() - 1)];
    let args: Vec<Value> = match spec.args {
        ArgKind::Command => split_words(&e.command).into_iter().map(Value::Str).collect(),
        ArgKind::Shell => vec![Value::Str(e.command.clone())],
        ArgKind::Text => vec![Value::Str(e.arg.clone())],
        ArgKind::None => vec![],
    };
    let mut props: Vec<(String, Value)> = Vec::new();
    if !e.repeat {
        props.push(("repeat".to_string(), Value::Bool(false)));
    }
    if let Ok(ms) = e.cooldown.trim().parse::<i64>() {
        if ms > 0 {
            props.push(("cooldown-ms".to_string(), Value::Int(ms)));
        }
    }
    if e.allow_locked && matches!(spec.args, ArgKind::Command | ArgKind::Shell) {
        props.push(("allow-when-locked".to_string(), Value::Bool(true)));
    }
    let mut actions = vec![BindAction { name: spec.name.to_string(), args }];
    actions.extend(e.extra.iter().cloned());
    Bind { key: e.key.trim().to_string(), props, actions }
}

/// Join spawn args into a command line, quoting words with spaces.
pub(super) fn join_words(words: &[String]) -> String {
    words
        .iter()
        .map(|w| {
            if w.is_empty() || w.chars().any(|c| c.is_whitespace() || c == '"' || c == '\\') {
                format!("\"{}\"", w.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                w.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Split a command line into words (double quotes and backslash escapes).
pub(super) fn split_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote = false;
    let mut esc = false;
    let mut has = false;
    for c in s.chars() {
        if esc {
            cur.push(c);
            esc = false;
            has = true;
        } else if c == '\\' {
            esc = true;
            has = true;
        } else if c == '"' {
            quote = !quote;
            has = true;
        } else if c.is_whitespace() && !quote {
            if has {
                out.push(std::mem::take(&mut cur));
                has = false;
            }
        } else {
            cur.push(c);
            has = true;
        }
    }
    if has {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, action: &str, source: &str) -> BindEntry {
        let bind = Bind { key: key.to_string(), props: vec![], actions: vec![BindAction { name: action.to_string(), args: vec![] }] };
        let managed = source == "settings.kdl";
        let disabled = niri_binds::is_noop(&bind);
        BindEntry { bind, source: std::path::PathBuf::from(source), managed, disabled }
    }

    fn state_with(entries: Vec<BindEntry>) -> State {
        State { loaded: true, entries, ..Default::default() }
    }

    #[test]
    fn word_split_and_join_round_trip() {
        let words = vec!["sh".to_string(), "-c".to_string(), "echo hi".to_string()];
        let line = join_words(&words);
        assert_eq!(line, "sh -c \"echo hi\"");
        assert_eq!(split_words(&line), words);
        assert_eq!(split_words("a b"), vec!["a", "b"]);
        assert_eq!(split_words(""), Vec::<String>::new());
        assert_eq!(split_words("\"a b\" c"), vec!["a b", "c"]);
    }

    #[test]
    fn edit_round_trips_a_spawn_sh_bind() {
        let b = Bind {
            key: "Mod+T".to_string(),
            props: vec![("repeat".to_string(), Value::Bool(false)), ("cooldown-ms".to_string(), Value::Int(150))],
            actions: vec![BindAction { name: "spawn-sh".to_string(), args: vec![Value::Str("echo hi".to_string())] }],
        };
        let e = bind_to_edit(&b);
        assert_eq!(e.command, "echo hi");
        assert!(!e.repeat);
        assert_eq!(e.cooldown, "150");
        assert_eq!(e.original.as_deref(), Some("Mod+T"));
        let back = edit_to_bind(&e);
        assert_eq!(back.key, "Mod+T");
        assert_eq!(back.actions[0].name, "spawn-sh");
        assert_eq!(back.actions[0].args[0].as_str(), Some("echo hi"));
        assert!(back.props.iter().any(|(k, v)| k == "repeat" && v.as_bool() == Some(false)));
        assert!(back.props.iter().any(|(k, v)| k == "cooldown-ms" && v.as_i64() == Some(150)));
    }

    #[test]
    fn edit_to_bind_allow_locked_only_for_spawn() {
        let mut e = bind_to_edit(&Bind { key: "Mod+Q".into(), props: vec![], actions: vec![BindAction { name: "close-window".into(), args: vec![] }] });
        e.allow_locked = true;
        let b = edit_to_bind(&e);
        assert!(!b.props.iter().any(|(k, _)| k == "allow-when-locked"), "non-spawn ignores it");
        e.action = niri_binds::action_index("spawn-sh").unwrap();
        e.command = ":".into();
        let b2 = edit_to_bind(&e);
        assert!(b2.props.iter().any(|(k, v)| k == "allow-when-locked" && v.as_bool() == Some(true)));
    }

    #[test]
    fn conflict_note_ignores_the_bind_being_edited() {
        let kb = state_with(vec![entry("Mod+Q", "close-window", "config.kdl")]);
        let mut e = bind_to_edit(&kb.entries[0].bind);
        assert!(conflict_note(&kb, &e).is_none(), "same key, same bind");
        e.key = "Mod+W".into();
        assert!(conflict_note(&kb, &e).is_none());
        // A new bind clashing with Mod+Q conflicts.
        let add = Edit { key: "Super+Q".into(), action: 0, command: String::new(), arg: String::new(), repeat: true, cooldown: String::new(), allow_locked: false, original: None, extra: vec![] };
        assert!(conflict_note(&kb, &add).is_some());
    }

    #[test]
    fn row_count_tracks_list_and_edit() {
        let mut kb = state_with(vec![entry("Mod+Q", "close-window", "config.kdl"), entry("Mod+W", "screenshot", "config.kdl")]);
        assert_eq!(kb.row_count(), LIST_HEAD + 2);
        kb.query = "screenshot".into();
        assert_eq!(kb.row_count(), LIST_HEAD + 1);
        kb.edit = Some(bind_to_edit(&kb.entries[0].bind));
        assert_eq!(kb.row_count(), EDIT_ROWS);
    }

    #[test]
    fn key_edits_the_focused_field() {
        let mut app = AppState::default();
        app.keybinds = state_with(vec![]);
        // List mode: search.
        assert!(key(&mut app, Key::Text("m".into())));
        assert_eq!(app.keybinds.query, "m");
        assert!(key(&mut app, Key::Backspace));
        assert_eq!(app.keybinds.query, "");
        // Edit mode: command field.
        app.keybinds.edit = Some(Edit { key: "Mod+T".into(), action: niri_binds::action_index("spawn-sh").unwrap(), command: String::new(), arg: String::new(), repeat: true, cooldown: String::new(), allow_locked: false, original: None, extra: vec![] });
        app.keybinds.field = FIELD_COMMAND;
        assert!(key(&mut app, Key::Text("hi".into())));
        assert_eq!(app.keybinds.edit.as_ref().unwrap().command, "hi");
    }

    #[test]
    fn capture_records_the_combo() {
        let mut app = AppState::default();
        app.keybinds.edit = Some(Edit { key: String::new(), action: 0, command: String::new(), arg: String::new(), repeat: true, cooldown: String::new(), allow_locked: false, original: None, extra: vec![] });
        assert!(capture(&mut app, "Mod+Shift+Q".into()));
        assert_eq!(app.keybinds.edit.as_ref().unwrap().key, "Mod+Shift+Q");
    }

    #[test]
    fn press_add_select_cancel_and_options() {
        let mut app = AppState::default();
        app.keybinds = state_with(vec![entry("Mod+Q", "close-window", "config.kdl")]);
        assert!(press(&mut app, Act::KbAdd, 0, "A"));
        assert!(app.keybinds.edit.is_some());
        assert!(app.keybinds.edit.as_ref().unwrap().original.is_none());
        assert!(press(&mut app, Act::KbCancel, 0, "A"));
        assert!(app.keybinds.edit.is_none());
        // Select the first filtered row.
        assert!(press(&mut app, Act::KbSelect(0), 0, "A"));
        assert_eq!(app.keybinds.edit.as_ref().unwrap().original.as_deref(), Some("Mod+Q"));
        // Toggle repeat.
        let before = app.keybinds.edit.as_ref().unwrap().repeat;
        assert!(press(&mut app, Act::KbRepeat, 0, "A"));
        assert_ne!(app.keybinds.edit.as_ref().unwrap().repeat, before);
        // Cycle action.
        assert!(press(&mut app, Act::KbAction(3), 0, "A"));
        assert_eq!(app.keybinds.edit.as_ref().unwrap().action, 3);
    }

    #[test]
    fn save_and_delete_write_settings_kdl() {
        let base = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target"));
        let dir = base.join("test-tmp").join(format!("kb-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "binds {\n    Mod+Q { close-window; }\n}\ninclude optional=true \"settings.kdl\"\n").unwrap();
        let mut app = AppState::default();
        app.keybinds = State { dir_override: Some(dir.clone()), ..Default::default() };
        app.keybinds.ensure_loaded();
        assert_eq!(app.keybinds.entries.len(), 1);
        // Add a bind and save.
        press(&mut app, Act::KbAdd, 0, "A");
        {
            let e = app.keybinds.edit.as_mut().unwrap();
            e.key = "Mod+X".into();
            e.action = niri_binds::action_index("screenshot").unwrap();
        }
        assert!(press(&mut app, Act::KbSave, 0, "A"));
        assert!(app.keybinds.edit.is_none());
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("Mod+X"));
        assert!(app.keybinds.entries.iter().any(|e| e.bind.key == "Mod+X" && e.managed));
        // Delete the config bind Mod+Q -> no-op override (config untouched).
        let pos = app.keybinds.filtered().iter().position(|&i| app.keybinds.entries[i].bind.key == "Mod+Q").unwrap();
        press(&mut app, Act::KbSelect(pos as u8), 0, "A");
        assert!(press(&mut app, Act::KbDelete, 0, "A"));
        let cfg = std::fs::read_to_string(dir.join("config.kdl")).unwrap();
        assert!(cfg.contains("Mod+Q { close-window; }"), "config.kdl never edited");
        let q = app.keybinds.entries.iter().find(|e| e.bind.key == "Mod+Q").unwrap();
        assert!(q.disabled && q.managed, "disabled via a managed no-op override");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fonts() -> FontSet {
        let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
        FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
    }

    fn view_with(kb: State) -> View {
        View {
            mons: vec![Mon { name: "A".into(), look: 0, size: (1920, 1080), scale: 1.0, bar: Default::default(), dock_on: false, dock_edge: Edge::Bottom, dock_mode: Mode::Dodge, dock_reserve: false }],
            here: 0,
            sel: 0,
            page: PAGE_KEYBINDS,
            carry: None,
            missing: Vec::new(),
            bar_look: 0,
            idle: Default::default(),
            night: Default::default(),
            niri: true,
            xic: None,
            monitors: Default::default(),
            kb,
            effects: Default::default(),
            layout: Default::default(),
            autostart: Default::default(),
            input: Default::default(),
        }
    }

    #[test]
    fn layout_list_and_edit_stay_in_the_page_box() {
        let f = fonts();
        let mut kb = state_with(vec![entry("Mod+Q", "close-window", "config.kdl"), entry("Mod+W", "screenshot", "settings.kdl")]);
        // List mode: an Add target and a row target per bind.
        let v = view_with(kb.clone());
        let d = super::super::layout(&v, None, &f, &SetAnim::default(), 0);
        let h = super::super::height(&v);
        assert!(d.hits.iter().any(|hit| hit.target == Act::KbAdd.target()));
        assert!(d.hits.iter().any(|hit| hit.target == Act::KbSelect(0).target()));
        for hit in &d.hits {
            if matches!(hit.target, Target::Setting(24, ..)) {
                continue; // sidebar navigation
            }
            assert!(hit.area.x >= SIDE_W + PAD && hit.area.right() <= W - PAD, "{:?} outside the page box", hit.area);
            assert!(hit.area.bottom() <= h - PAD + 1, "{:?} below the panel", hit.area);
        }
        // Edit mode: Save/Delete/Cancel/Record targets present and in bounds.
        kb.edit = Some(bind_to_edit(&kb.entries[0].bind));
        let v = view_with(kb);
        let d = super::super::layout(&v, None, &f, &SetAnim::default(), 0);
        for act in [Act::KbSave, Act::KbDelete, Act::KbCancel, Act::KbRecord, Act::KbRepeat] {
            assert!(d.hits.iter().any(|hit| hit.target == act.target()), "{act:?} missing");
        }
        for hit in &d.hits {
            if matches!(hit.target, Target::Setting(24, ..)) {
                continue;
            }
            assert!(hit.area.x >= SIDE_W + PAD && hit.area.right() <= W - PAD);
            assert!(hit.area.bottom() <= h - PAD + 1);
        }
    }

    #[test]
    fn shell_capture_combo_routes_to_the_page_and_escape_cancels() {
        let mut app = AppState::default();
        app.keybinds = state_with(vec![]);
        app.keybinds.edit = Some(Edit { key: String::new(), action: 0, command: String::new(), arg: String::new(), repeat: true, cooldown: String::new(), allow_locked: false, original: None, extra: vec![] });
        app.settings_capture = Some(PAGE_KEYBINDS);
        app.settings_capture_combo("Mod+Shift+Q".into());
        assert_eq!(app.keybinds.edit.as_ref().unwrap().key, "Mod+Shift+Q");
        assert!(app.settings_capture.is_none(), "capture ends after one combo");
        // Escape cancels without recording.
        app.keybinds.edit.as_mut().unwrap().key = String::new();
        app.settings_capture = Some(PAGE_KEYBINDS);
        app.settings_capture_combo("Escape".into());
        assert!(app.settings_capture.is_none());
        assert_eq!(app.keybinds.edit.as_ref().unwrap().key, "", "Escape records nothing");
    }

    #[test]
    fn edit_preserves_trailing_actions() {
        let b = Bind {
            key: "Mod+Q".into(),
            props: vec![],
            actions: vec![
                BindAction { name: "spawn-sh".into(), args: vec![Value::Str("echo one".into())] },
                BindAction { name: "close-window".into(), args: vec![] },
            ],
        };
        let e = bind_to_edit(&b);
        assert_eq!(e.extra.len(), 1, "trailing action carried");
        let back = edit_to_bind(&e);
        assert_eq!(back.actions.len(), 2, "no silent truncation");
        assert_eq!(back.actions[0].name, "spawn-sh");
        assert_eq!(back.actions[1].name, "close-window");
    }

    #[test]
    fn escape_cancel_leaves_the_keyboard_live() {
        let mut app = AppState::default();
        app.keybinds = state_with(vec![]);
        app.keybinds.edit = Some(Edit { key: "Mod+T".into(), action: niri_binds::action_index("spawn-sh").unwrap(), command: String::new(), arg: String::new(), repeat: true, cooldown: String::new(), allow_locked: false, original: None, extra: vec![] });
        app.keybinds.field = FIELD_COMMAND;
        app.settings_capture = Some(PAGE_KEYBINDS);
        app.settings_capture_combo("Escape".into());
        assert!(app.settings_capture.is_none());
        // The form is no longer stuck: typing edits the command field again.
        assert!(key(&mut app, Key::Text("x".into())));
        assert_eq!(app.keybinds.edit.as_ref().unwrap().command, "x");
    }

    /// Render the Keybinds page to a PPM for eyeballing:
    /// `XIQ_PREVIEW=/path/s.ppm XIQ_SCALE=1.5 cargo test keybinds_preview -- --ignored`
    #[test]
    #[ignore]
    fn keybinds_preview() {
        let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
        let sc = std::env::var("XIQ_SCALE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
        let scroll = std::env::var("XIQ_SCROLL").ok().and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        let f = fonts();
        let kb = state_with(vec![
            entry("Mod+Q", "close-window", "config.kdl"),
            entry("Mod+Return", "spawn-sh", "config.kdl"),
            entry("Mod+X", "screenshot", "settings.kdl"),
            entry("XF86AudioMute", "spawn-sh", "config.kdl"),
        ]);
        let v = view_with(kb);
        let d = super::super::layout(&v, None, &f, &SetAnim::default(), scroll);
        let h = super::super::height(&v);
        let (w, hpx) = (crate::app::surface::up(W, sc), crate::app::surface::up(h, sc));
        let mut fb = crate::ui::render::fb::Framebuf::new(w, hpx);
        fb.view().fill(0xFF_44_50_60);
        let mut b = fb.view().with_scale(sc);
        let r = crate::ui::scene::CpuRenderer::new(&f);
        r.render(&d.items[..d.page_start], &mut b.clipped(Rect::new(0, 0, W, h)));
        r.render(&d.items[d.page_start..], &mut b.clipped(Rect::new(0, 0, W, h)).clipped(super::super::viewport(&v)));
        let mut out = format!("P6 {w} {hpx} 255\n").into_bytes();
        for y in 0..hpx {
            for x in 0..w {
                let p = fb.pixel(x, y);
                out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
            }
        }
        std::fs::write(path, out).unwrap();
    }
}
