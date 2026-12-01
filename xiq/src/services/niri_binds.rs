//! niri keybind management: the action catalog, the merged bind list with
//! sources, search, conflict detection, and the settings.kdl override planning
//! behind the Keybinds page (T4). Pure logic over [`crate::services::niri_cfg`];
//! the only IO is reading the config chain and writing the managed include.
//!
//! niri loads no implicit default binds — the "defaults" are the config file's
//! own `binds` block, which the GUI never edits. A bind cannot be removed with
//! an empty action (niri rejects it) and there is no unbind, so *deleting* a
//! config bind writes a harmless no-op override (`spawn-sh ":"`) into the later
//! settings.kdl include; a bind that lives only in settings.kdl is removed
//! outright. See the niri wiki Key Bindings / Include pages.

use std::io;
use std::path::{Path, PathBuf};

use crate::services::niri_cfg::{self, Bind, BindAction, Doc, FlatNode, Value};

// --------------------------------------------------------------- catalog --

/// How an action's arguments are edited in the picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArgKind {
    /// No arguments.
    None,
    /// `spawn`: a program plus separate arguments.
    Command,
    /// `spawn-sh`: a single shell command string.
    Shell,
    /// A single string argument (workspace name, layout, monitor, size …).
    Text,
}

/// One bindable action, as `niri msg action` lists it.
#[derive(Clone, Debug)]
pub struct ActionSpec {
    pub name: &'static str,
    pub desc: &'static str,
    pub args: ArgKind,
}

/// The bindable action catalog (from `niri msg action --help` / the wiki).
/// `spawn` / `spawn-sh` get command editing; the rest are listed for picking.
pub const ACTIONS: &[ActionSpec] = &[
    ActionSpec { name: "spawn", desc: "Run a program (args separate)", args: ArgKind::Command },
    ActionSpec { name: "spawn-sh", desc: "Run a command through the shell", args: ArgKind::Shell },
    ActionSpec { name: "close-window", desc: "Close the focused window", args: ArgKind::None },
    ActionSpec { name: "fullscreen-window", desc: "Toggle fullscreen", args: ArgKind::None },
    ActionSpec { name: "toggle-windowed-fullscreen", desc: "Toggle fake fullscreen", args: ArgKind::None },
    ActionSpec { name: "toggle-window-floating", desc: "Float / tile the window", args: ArgKind::None },
    ActionSpec { name: "move-window-to-floating", desc: "Move to floating", args: ArgKind::None },
    ActionSpec { name: "move-window-to-tiling", desc: "Move to tiling", args: ArgKind::None },
    ActionSpec { name: "focus-floating", desc: "Focus the floating layout", args: ArgKind::None },
    ActionSpec { name: "focus-tiling", desc: "Focus the tiling layout", args: ArgKind::None },
    ActionSpec { name: "switch-focus-between-floating-and-tiling", desc: "Toggle focus floating/tiling", args: ArgKind::None },
    ActionSpec { name: "maximize-column", desc: "Maximize the column", args: ArgKind::None },
    ActionSpec { name: "maximize-window-to-edges", desc: "Maximize window to edges", args: ArgKind::None },
    ActionSpec { name: "toggle-column-tabbed-display", desc: "Toggle tabbed column", args: ArgKind::None },
    ActionSpec { name: "toggle-window-rule-opacity", desc: "Toggle window opacity", args: ArgKind::None },
    ActionSpec { name: "center-column", desc: "Center the column", args: ArgKind::None },
    ActionSpec { name: "center-window", desc: "Center the window", args: ArgKind::None },
    ActionSpec { name: "center-visible-columns", desc: "Center visible columns", args: ArgKind::None },
    ActionSpec { name: "focus-column-left", desc: "Focus column left", args: ArgKind::None },
    ActionSpec { name: "focus-column-right", desc: "Focus column right", args: ArgKind::None },
    ActionSpec { name: "focus-column-first", desc: "Focus first column", args: ArgKind::None },
    ActionSpec { name: "focus-column-last", desc: "Focus last column", args: ArgKind::None },
    ActionSpec { name: "focus-column-or-monitor-left", desc: "Focus column/monitor left", args: ArgKind::None },
    ActionSpec { name: "focus-column-or-monitor-right", desc: "Focus column/monitor right", args: ArgKind::None },
    ActionSpec { name: "focus-window-down", desc: "Focus window below", args: ArgKind::None },
    ActionSpec { name: "focus-window-up", desc: "Focus window above", args: ArgKind::None },
    ActionSpec { name: "focus-window-or-monitor-up", desc: "Focus window/monitor above", args: ArgKind::None },
    ActionSpec { name: "focus-window-or-monitor-down", desc: "Focus window/monitor below", args: ArgKind::None },
    ActionSpec { name: "focus-window-previous", desc: "Focus previous window", args: ArgKind::None },
    ActionSpec { name: "move-column-left", desc: "Move column left", args: ArgKind::None },
    ActionSpec { name: "move-column-right", desc: "Move column right", args: ArgKind::None },
    ActionSpec { name: "move-column-left-or-to-monitor-left", desc: "Move column left / to monitor", args: ArgKind::None },
    ActionSpec { name: "move-column-right-or-to-monitor-right", desc: "Move column right / to monitor", args: ArgKind::None },
    ActionSpec { name: "move-window-down", desc: "Move window down", args: ArgKind::None },
    ActionSpec { name: "move-window-up", desc: "Move window up", args: ArgKind::None },
    ActionSpec { name: "consume-or-expel-window-left", desc: "Consume/expel window left", args: ArgKind::None },
    ActionSpec { name: "consume-or-expel-window-right", desc: "Consume/expel window right", args: ArgKind::None },
    ActionSpec { name: "consume-window-into-column", desc: "Consume window into column", args: ArgKind::None },
    ActionSpec { name: "expel-window-from-column", desc: "Expel window from column", args: ArgKind::None },
    ActionSpec { name: "swap-window-left", desc: "Swap window left", args: ArgKind::None },
    ActionSpec { name: "swap-window-right", desc: "Swap window right", args: ArgKind::None },
    ActionSpec { name: "switch-preset-column-width", desc: "Cycle preset column widths", args: ArgKind::None },
    ActionSpec { name: "switch-preset-column-width-back", desc: "Cycle widths backwards", args: ArgKind::None },
    ActionSpec { name: "set-column-width", desc: "Set column width (e.g. -10%)", args: ArgKind::Text },
    ActionSpec { name: "expand-column-to-available-width", desc: "Expand column to available", args: ArgKind::None },
    ActionSpec { name: "set-window-width", desc: "Set window width", args: ArgKind::Text },
    ActionSpec { name: "set-window-height", desc: "Set window height", args: ArgKind::Text },
    ActionSpec { name: "reset-window-height", desc: "Reset window height", args: ArgKind::None },
    ActionSpec { name: "focus-workspace-down", desc: "Focus workspace below", args: ArgKind::None },
    ActionSpec { name: "focus-workspace-up", desc: "Focus workspace above", args: ArgKind::None },
    ActionSpec { name: "focus-workspace-previous", desc: "Focus previous workspace", args: ArgKind::None },
    ActionSpec { name: "focus-workspace", desc: "Focus workspace by name/index", args: ArgKind::Text },
    ActionSpec { name: "move-column-to-workspace-down", desc: "Move column to workspace below", args: ArgKind::None },
    ActionSpec { name: "move-column-to-workspace-up", desc: "Move column to workspace above", args: ArgKind::None },
    ActionSpec { name: "move-column-to-workspace", desc: "Move column to workspace", args: ArgKind::Text },
    ActionSpec { name: "move-window-to-workspace-down", desc: "Move window to workspace below", args: ArgKind::None },
    ActionSpec { name: "move-window-to-workspace-up", desc: "Move window to workspace above", args: ArgKind::None },
    ActionSpec { name: "move-window-to-workspace", desc: "Move window to workspace", args: ArgKind::Text },
    ActionSpec { name: "move-workspace-down", desc: "Move workspace down", args: ArgKind::None },
    ActionSpec { name: "move-workspace-up", desc: "Move workspace up", args: ArgKind::None },
    ActionSpec { name: "set-workspace-name", desc: "Name the focused workspace", args: ArgKind::Text },
    ActionSpec { name: "unset-workspace-name", desc: "Unname the workspace", args: ArgKind::None },
    ActionSpec { name: "focus-monitor-left", desc: "Focus monitor left", args: ArgKind::None },
    ActionSpec { name: "focus-monitor-right", desc: "Focus monitor right", args: ArgKind::None },
    ActionSpec { name: "focus-monitor-up", desc: "Focus monitor above", args: ArgKind::None },
    ActionSpec { name: "focus-monitor-down", desc: "Focus monitor below", args: ArgKind::None },
    ActionSpec { name: "focus-monitor", desc: "Focus monitor by name", args: ArgKind::Text },
    ActionSpec { name: "move-column-to-monitor-left", desc: "Move column to monitor left", args: ArgKind::None },
    ActionSpec { name: "move-column-to-monitor-right", desc: "Move column to monitor right", args: ArgKind::None },
    ActionSpec { name: "move-column-to-monitor", desc: "Move column to monitor", args: ArgKind::Text },
    ActionSpec { name: "move-window-to-monitor", desc: "Move window to monitor", args: ArgKind::Text },
    ActionSpec { name: "move-workspace-to-monitor", desc: "Move workspace to monitor", args: ArgKind::Text },
    ActionSpec { name: "switch-layout", desc: "Switch keyboard layout", args: ArgKind::Text },
    ActionSpec { name: "show-hotkey-overlay", desc: "Show the hotkey overlay", args: ArgKind::None },
    ActionSpec { name: "toggle-overview", desc: "Toggle the overview", args: ArgKind::None },
    ActionSpec { name: "open-overview", desc: "Open the overview", args: ArgKind::None },
    ActionSpec { name: "close-overview", desc: "Close the overview", args: ArgKind::None },
    ActionSpec { name: "screenshot", desc: "Open the screenshot UI", args: ArgKind::None },
    ActionSpec { name: "screenshot-screen", desc: "Screenshot the focused screen", args: ArgKind::None },
    ActionSpec { name: "screenshot-window", desc: "Screenshot the focused window", args: ArgKind::None },
    ActionSpec { name: "do-screen-transition", desc: "Crossfade screen transition", args: ArgKind::None },
    ActionSpec { name: "toggle-keyboard-shortcuts-inhibit", desc: "Toggle shortcuts inhibitor", args: ArgKind::None },
    ActionSpec { name: "power-off-monitors", desc: "Power off monitors (DPMS)", args: ArgKind::None },
    ActionSpec { name: "power-on-monitors", desc: "Power on monitors", args: ArgKind::None },
    ActionSpec { name: "quit", desc: "Exit niri", args: ArgKind::None },
    ActionSpec { name: "load-config-file", desc: "Reload the config", args: ArgKind::None },
    ActionSpec { name: "focus-column", desc: "Focus column by index", args: ArgKind::Text },
    ActionSpec { name: "focus-column-left-or-last", desc: "Focus column left, looping", args: ArgKind::None },
    ActionSpec { name: "focus-column-right-or-first", desc: "Focus column right, looping", args: ArgKind::None },
    ActionSpec { name: "focus-window", desc: "Focus window by id", args: ArgKind::Text },
    ActionSpec { name: "focus-window-in-column", desc: "Focus window in column by index", args: ArgKind::Text },
    ActionSpec { name: "focus-window-top", desc: "Focus topmost window", args: ArgKind::None },
    ActionSpec { name: "focus-window-bottom", desc: "Focus bottommost window", args: ArgKind::None },
    ActionSpec { name: "focus-window-down-or-top", desc: "Focus window below or topmost", args: ArgKind::None },
    ActionSpec { name: "focus-window-up-or-bottom", desc: "Focus window above or bottommost", args: ArgKind::None },
    ActionSpec { name: "focus-window-down-or-column-left", desc: "Focus window below / column left", args: ArgKind::None },
    ActionSpec { name: "focus-window-down-or-column-right", desc: "Focus window below / column right", args: ArgKind::None },
    ActionSpec { name: "focus-window-up-or-column-left", desc: "Focus window above / column left", args: ArgKind::None },
    ActionSpec { name: "focus-window-up-or-column-right", desc: "Focus window above / column right", args: ArgKind::None },
    ActionSpec { name: "focus-window-or-workspace-down", desc: "Focus window / workspace below", args: ArgKind::None },
    ActionSpec { name: "focus-window-or-workspace-up", desc: "Focus window / workspace above", args: ArgKind::None },
    ActionSpec { name: "focus-monitor-previous", desc: "Focus previous monitor", args: ArgKind::None },
    ActionSpec { name: "focus-monitor-next", desc: "Focus next monitor", args: ArgKind::None },
    ActionSpec { name: "move-column-to-first", desc: "Move column to start", args: ArgKind::None },
    ActionSpec { name: "move-column-to-last", desc: "Move column to end", args: ArgKind::None },
    ActionSpec { name: "move-column-to-index", desc: "Move column to index", args: ArgKind::Text },
    ActionSpec { name: "move-column-to-monitor-up", desc: "Move column to monitor above", args: ArgKind::None },
    ActionSpec { name: "move-column-to-monitor-down", desc: "Move column to monitor below", args: ArgKind::None },
    ActionSpec { name: "move-column-to-monitor-previous", desc: "Move column to previous monitor", args: ArgKind::None },
    ActionSpec { name: "move-column-to-monitor-next", desc: "Move column to next monitor", args: ArgKind::None },
    ActionSpec { name: "move-window-to-monitor-left", desc: "Move window to monitor left", args: ArgKind::None },
    ActionSpec { name: "move-window-to-monitor-right", desc: "Move window to monitor right", args: ArgKind::None },
    ActionSpec { name: "move-window-to-monitor-up", desc: "Move window to monitor above", args: ArgKind::None },
    ActionSpec { name: "move-window-to-monitor-down", desc: "Move window to monitor below", args: ArgKind::None },
    ActionSpec { name: "move-window-to-monitor-previous", desc: "Move window to previous monitor", args: ArgKind::None },
    ActionSpec { name: "move-window-to-monitor-next", desc: "Move window to next monitor", args: ArgKind::None },
    ActionSpec { name: "move-window-down-or-to-workspace-down", desc: "Move window down / to workspace below", args: ArgKind::None },
    ActionSpec { name: "move-window-up-or-to-workspace-up", desc: "Move window up / to workspace above", args: ArgKind::None },
    ActionSpec { name: "move-workspace-to-index", desc: "Move workspace to index", args: ArgKind::Text },
    ActionSpec { name: "move-workspace-to-monitor-left", desc: "Move workspace to monitor left", args: ArgKind::None },
    ActionSpec { name: "move-workspace-to-monitor-right", desc: "Move workspace to monitor right", args: ArgKind::None },
    ActionSpec { name: "move-workspace-to-monitor-up", desc: "Move workspace to monitor above", args: ArgKind::None },
    ActionSpec { name: "move-workspace-to-monitor-down", desc: "Move workspace to monitor below", args: ArgKind::None },
    ActionSpec { name: "move-workspace-to-monitor-previous", desc: "Move workspace to previous monitor", args: ArgKind::None },
    ActionSpec { name: "move-workspace-to-monitor-next", desc: "Move workspace to next monitor", args: ArgKind::None },
    ActionSpec { name: "move-floating-window", desc: "Move a floating window", args: ArgKind::Text },
    ActionSpec { name: "set-column-display", desc: "Set column display (normal/tabbed)", args: ArgKind::Text },
    ActionSpec { name: "switch-preset-window-width", desc: "Cycle preset window widths", args: ArgKind::None },
    ActionSpec { name: "switch-preset-window-width-back", desc: "Cycle window widths backwards", args: ArgKind::None },
    ActionSpec { name: "switch-preset-window-height", desc: "Cycle preset window heights", args: ArgKind::None },
    ActionSpec { name: "switch-preset-window-height-back", desc: "Cycle window heights backwards", args: ArgKind::None },
    ActionSpec { name: "toggle-window-urgent", desc: "Toggle window urgent", args: ArgKind::Text },
    ActionSpec { name: "set-window-urgent", desc: "Set window urgent", args: ArgKind::Text },
    ActionSpec { name: "unset-window-urgent", desc: "Unset window urgent", args: ArgKind::Text },
    ActionSpec { name: "set-dynamic-cast-window", desc: "Cast a window", args: ArgKind::Text },
    ActionSpec { name: "set-dynamic-cast-monitor", desc: "Cast a monitor", args: ArgKind::Text },
    ActionSpec { name: "clear-dynamic-cast-target", desc: "Clear the cast target", args: ArgKind::None },
    ActionSpec { name: "stop-cast", desc: "Stop a screencast", args: ArgKind::Text },
    ActionSpec { name: "toggle-debug-tint", desc: "Toggle debug tint", args: ArgKind::None },
    ActionSpec { name: "debug-toggle-opaque-regions", desc: "Toggle opaque-region debug", args: ArgKind::None },
    ActionSpec { name: "debug-toggle-damage", desc: "Toggle damage debug", args: ArgKind::None },
];

/// Look up an action by name.
#[allow(dead_code)] // exercised by tests; the picker uses action_index
pub fn action_spec(name: &str) -> Option<&'static ActionSpec> {
    ACTIONS.iter().find(|a| a.name == name)
}

/// Index of an action in the catalog (for the picker), if present.
pub fn action_index(name: &str) -> Option<usize> {
    ACTIONS.iter().position(|a| a.name == name)
}

// ------------------------------------------------------------ bind entries --

/// A merged bind as the list shows it, with where it came from.
#[derive(Clone, Debug, PartialEq)]
pub struct BindEntry {
    pub bind: Bind,
    pub source: PathBuf,
    /// Its effective source is the managed settings.kdl (editable/removable).
    pub managed: bool,
    /// It is a no-op override (a disabled config bind).
    pub disabled: bool,
}

impl BindEntry {
    pub fn summary(&self) -> String {
        summary(&self.bind)
    }
}

/// A short human summary of a bind's actions.
pub fn summary(bind: &Bind) -> String {
    let Some(a) = bind.actions.first() else { return "(none)".to_string() };
    let strs: Vec<&str> = a.args.iter().filter_map(|v| v.as_str()).collect();
    let mut s = match a.name.as_str() {
        "spawn" => format!("spawn {}", strs.join(" ")),
        "spawn-sh" => format!("sh: {}", strs.first().copied().unwrap_or("")),
        _ => {
            if strs.is_empty() {
                a.name.clone()
            } else {
                format!("{} {}", a.name, strs.join(" "))
            }
        }
    };
    if bind.actions.len() > 1 {
        s.push_str(&format!(" (+{})", bind.actions.len() - 1));
    }
    s
}

/// The no-op command used to disable a config bind (the POSIX shell null cmd).
pub const NOOP_COMMAND: &str = ":";

/// A bind that does nothing, used to override (disable) a config bind.
pub fn noop_bind(key: &str) -> Bind {
    Bind { key: key.to_string(), props: Vec::new(), actions: vec![BindAction { name: "spawn-sh".to_string(), args: vec![Value::Str(NOOP_COMMAND.to_string())] }] }
}

/// Whether a bind is the no-op override.
pub fn is_noop(bind: &Bind) -> bool {
    bind.actions.len() == 1 && bind.actions[0].name == "spawn-sh" && bind.actions[0].args.first().and_then(|v| v.as_str()) == Some(NOOP_COMMAND)
}

/// Build the display list from positionally-merged nodes (pure).
pub fn entries_from_flat(flat: &[FlatNode]) -> Vec<BindEntry> {
    niri_cfg::merged_binds(flat)
        .into_iter()
        .map(|m| {
            let managed = m.source.file_name().is_some_and(|f| f == "settings.kdl");
            let disabled = is_noop(&m.bind);
            BindEntry { bind: m.bind, source: m.source, managed, disabled }
        })
        .collect()
}

/// Read the merged bind list from the config chain (IO).
pub fn list(niri_dir: &Path) -> io::Result<Vec<BindEntry>> {
    let flat = niri_cfg::flatten_includes(&niri_dir.join("config.kdl"))?;
    Ok(entries_from_flat(&flat))
}

/// The managed overrides currently in settings.kdl (pure helper).
pub fn managed_from_doc(doc: &Doc) -> Vec<Bind> {
    doc.nodes_named("binds").flat_map(niri_cfg::binds).collect()
}

/// Read the managed overrides from settings.kdl (IO; empty when absent).
pub fn managed_binds(niri_dir: &Path) -> io::Result<Vec<Bind>> {
    let text = match std::fs::read_to_string(niri_dir.join("settings.kdl")) {
        Ok(t) => t,
        Err(_) => return Ok(Vec::new()),
    };
    let doc = Doc::parse(&text).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
    Ok(managed_from_doc(&doc))
}

// ------------------------------------------------------ search / conflicts --

/// Whether a bind matches a search query (all whitespace-separated terms must
/// appear in the key or the action summary, case-insensitive).
pub fn matches(entry: &BindEntry, query: &str) -> bool {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return true;
    }
    let hay = format!("{} {}", entry.bind.key, entry.summary()).to_lowercase();
    q.split_whitespace().all(|t| hay.contains(t))
}

/// Indices of the entries matching `query`, in list order.
pub fn filter(entries: &[BindEntry], query: &str) -> Vec<usize> {
    entries.iter().enumerate().filter(|(_, e)| matches(e, query)).map(|(i, _)| i).collect()
}

/// Normalize a modifier alias to niri's canonical spelling.
fn norm_mod(m: &str) -> String {
    match m.to_ascii_lowercase().as_str() {
        "super" | "win" | "mod" => "Mod".to_string(),
        "control" | "ctrl" => "Ctrl".to_string(),
        "shift" => "Shift".to_string(),
        "alt" => "Alt".to_string(),
        "mod5" | "iso_level3_shift" => "Mod5".to_string(),
        "mod2" | "numlock" => "Mod2".to_string(),
        _ => m.to_string(),
    }
}

/// Normalize a trigger key name (single ASCII letters upper-cased).
fn norm_trigger(t: &str) -> String {
    if t.len() == 1 && t.is_ascii() {
        t.to_ascii_uppercase()
    } else {
        t.to_string()
    }
}

/// Canonical form of a combo for comparison: modifiers normalized, sorted and
/// de-duplicated, trigger last. `Mod+Q` and `Super+Q` normalize alike.
pub fn normalize_key(key: &str) -> String {
    let parts: Vec<&str> = key.split('+').filter(|s| !s.is_empty()).collect();
    let Some((trigger, mods)) = parts.split_last() else { return key.to_string() };
    let mut mods: Vec<String> = mods.iter().map(|m| norm_mod(m)).collect();
    mods.sort();
    mods.dedup();
    let trigger = norm_trigger(trigger);
    if mods.is_empty() {
        trigger
    } else {
        format!("{}+{}", mods.join("+"), trigger)
    }
}

/// The first entry bound to the same (normalized) key, if any.
pub fn conflict<'a>(entries: &'a [BindEntry], key: &str) -> Option<&'a BindEntry> {
    let nk = normalize_key(key);
    entries.iter().find(|e| normalize_key(&e.bind.key) == nk)
}

// ------------------------------------------------------- override planning --

/// Replace the managed bind with this normalized key, or append it.
pub fn upsert(managed: &mut Vec<Bind>, bind: Bind) {
    let nk = normalize_key(&bind.key);
    if let Some(slot) = managed.iter_mut().find(|b| normalize_key(&b.key) == nk) {
        *slot = bind;
    } else {
        managed.push(bind);
    }
}

/// The new managed list after saving an add/edit. `original` is the key being
/// edited (None for an add); renaming removes the old managed override and, if
/// the old key is a config bind, disables it with a no-op (config.kdl is never
/// edited, so the old key would otherwise keep firing).
pub fn apply_save(managed: &[Bind], entries: &[BindEntry], original: Option<&str>, bind: Bind) -> Vec<Bind> {
    let mut out = managed.to_vec();
    if let Some(o) = original {
        let no = normalize_key(o);
        if no != normalize_key(&bind.key) {
            out.retain(|b| normalize_key(&b.key) != no);
            let old_is_config = entries.iter().find(|e| normalize_key(&e.bind.key) == no).is_some_and(|e| !e.managed);
            if old_is_config {
                upsert(&mut out, noop_bind(o));
            }
        }
    }
    upsert(&mut out, bind);
    out
}

/// The new managed list after deleting a bind: a user-added managed override is
/// removed; a config bind is disabled with a no-op override (config.kdl is never
/// edited). An already-disabled bind stays disabled (removing its no-op would
/// re-enable the config default).
pub fn apply_delete(managed: &[Bind], entries: &[BindEntry], key: &str) -> Vec<Bind> {
    let nk = normalize_key(key);
    let removable = entries.iter().find(|e| normalize_key(&e.bind.key) == nk).is_some_and(|e| e.managed && !e.disabled);
    let mut out = managed.to_vec();
    if removable {
        out.retain(|b| normalize_key(&b.key) != nk);
    } else {
        upsert(&mut out, noop_bind(key));
    }
    out
}

/// Write the managed overrides to settings.kdl (validated, last-good restore).
pub fn write(niri_dir: &Path, managed: &[Bind]) -> Result<(), String> {
    niri_cfg::apply_binds(niri_dir, managed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(key: &str, action: &str, source: &str) -> BindEntry {
        let bind = Bind { key: key.to_string(), props: vec![], actions: vec![BindAction { name: action.to_string(), args: vec![] }] };
        let managed = source == "settings.kdl";
        let disabled = is_noop(&bind);
        BindEntry { bind, source: PathBuf::from(source), managed, disabled }
    }

    #[test]
    fn catalog_has_spawn_and_common_actions() {
        assert_eq!(action_spec("spawn").unwrap().args, ArgKind::Command);
        assert_eq!(action_spec("spawn-sh").unwrap().args, ArgKind::Shell);
        assert!(action_spec("close-window").is_some());
        assert!(action_spec("focus-workspace").is_some());
        assert_eq!(action_index("spawn-sh"), Some(1));
        assert!(action_spec("not-an-action").is_none());
        // Every catalog name is unique.
        let mut names: Vec<&str> = ACTIONS.iter().map(|a| a.name).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), ACTIONS.len());
    }

    #[test]
    fn normalize_modifier_aliases_and_order() {
        assert_eq!(normalize_key("Mod+Q"), "Mod+Q");
        assert_eq!(normalize_key("Super+Q"), "Mod+Q");
        assert_eq!(normalize_key("Win+q"), "Mod+Q");
        assert_eq!(normalize_key("Shift+Mod+Q"), "Mod+Shift+Q");
        assert_eq!(normalize_key("Control+Alt+Delete"), "Alt+Ctrl+Delete");
        assert_eq!(normalize_key("Mod+Mod+Q"), "Mod+Q");
        assert_eq!(normalize_key("Return"), "Return");
    }

    #[test]
    fn conflict_detection_uses_normalized_keys() {
        let entries = vec![entry("Mod+Q", "close-window", "config.kdl"), entry("Mod+Return", "spawn", "config.kdl")];
        assert!(conflict(&entries, "Super+Q").is_some());
        assert!(conflict(&entries, "Mod+Shift+Q").is_none());
        assert!(conflict(&entries, "Mod+Return").is_some());
    }

    #[test]
    fn search_matches_key_and_action_terms() {
        let entries = vec![entry("Mod+Q", "close-window", "config.kdl"), entry("XF86AudioMute", "spawn-sh", "settings.kdl")];
        assert_eq!(filter(&entries, ""), vec![0, 1]);
        assert_eq!(filter(&entries, "mod"), vec![0]);
        assert_eq!(filter(&entries, "close"), vec![0]);
        assert_eq!(filter(&entries, "mute"), vec![1]);
        assert_eq!(filter(&entries, "mod close"), vec![0]);
        assert_eq!(filter(&entries, "nothing"), Vec::<usize>::new());
    }

    #[test]
    fn noop_bind_is_recognized() {
        let n = noop_bind("Mod+Q");
        assert!(is_noop(&n));
        assert!(!is_noop(&Bind { key: "Mod+Q".into(), props: vec![], actions: vec![BindAction { name: "close-window".into(), args: vec![] }] }));
        assert_eq!(summary(&n), "sh: :");
    }

    #[test]
    fn save_adds_and_renames_removing_the_old_override() {
        let managed = vec![noop_bind("Mod+Q")];
        let bind = Bind { key: "Mod+W".into(), props: vec![], actions: vec![BindAction { name: "close-window".into(), args: vec![] }] };
        let out = apply_save(&managed, &[], Some("Mod+Q"), bind);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].key, "Mod+W");
        // Add (no original) appends.
        let out2 = apply_save(&out, &[], None, noop_bind("Mod+X"));
        assert_eq!(out2.len(), 2);
        // Renaming a CONFIG bind disables the old key with a no-op override.
        let entries = vec![entry("Mod+T", "spawn", "config.kdl")];
        let new = Bind { key: "Mod+Y".into(), props: vec![], actions: vec![BindAction { name: "screenshot".into(), args: vec![] }] };
        let out3 = apply_save(&[], &entries, Some("Mod+T"), new);
        assert_eq!(out3.len(), 2);
        assert!(out3.iter().find(|b| b.key == "Mod+T").is_some_and(is_noop), "old config key disabled");
        assert!(out3.iter().any(|b| b.key == "Mod+Y"));
    }

    #[test]
    fn delete_managed_removes_but_delete_config_disables() {
        let entries = vec![entry("Mod+Q", "close-window", "config.kdl"), entry("Mod+X", "screenshot", "settings.kdl")];
        let managed = vec![Bind { key: "Mod+X".into(), props: vec![], actions: vec![BindAction { name: "screenshot".into(), args: vec![] }] }];
        // Deleting a managed override removes it.
        let out = apply_delete(&managed, &entries, "Mod+X");
        assert!(out.is_empty());
        // Deleting a config bind writes a no-op override (config untouched).
        let out2 = apply_delete(&managed, &entries, "Mod+Q");
        assert_eq!(out2.len(), 2);
        let q = out2.iter().find(|b| b.key == "Mod+Q").unwrap();
        assert!(is_noop(q));
        // Deleting an already-disabled bind keeps it disabled (no re-enable).
        let disabled_entries = vec![BindEntry { bind: noop_bind("Mod+Q"), source: PathBuf::from("settings.kdl"), managed: true, disabled: true }];
        let out3 = apply_delete(&out2, &disabled_entries, "Mod+Q");
        assert!(out3.iter().find(|b| b.key == "Mod+Q").is_some_and(is_noop));
    }

    #[test]
    fn entries_mark_managed_and_disabled() {
        let root = Doc::parse("binds {\n    Mod+Q { close-window; }\n}\n").unwrap();
        let over = Doc::parse("binds {\n    Mod+Q { spawn-sh \":\"; }\n    Mod+X { screenshot; }\n}\n").unwrap();
        let flat = vec![
            FlatNode { source: PathBuf::from("config.kdl"), node: root.node("binds").unwrap().clone() },
            FlatNode { source: PathBuf::from("settings.kdl"), node: over.node("binds").unwrap().clone() },
        ];
        let entries = entries_from_flat(&flat);
        assert_eq!(entries.len(), 2);
        let q = entries.iter().find(|e| e.bind.key == "Mod+Q").unwrap();
        assert!(q.managed && q.disabled, "the no-op override from settings.kdl");
        let x = entries.iter().find(|e| e.bind.key == "Mod+X").unwrap();
        assert!(x.managed && !x.disabled);
    }

    #[test]
    fn summary_forms() {
        let spawn = Bind { key: "Mod+T".into(), props: vec![], actions: vec![BindAction { name: "spawn".into(), args: vec![Value::Str("sh".into()), Value::Str("-c".into()), Value::Str("echo hi".into())] }] };
        assert_eq!(summary(&spawn), "spawn sh -c echo hi");
        let sh = Bind { key: "Mod+T".into(), props: vec![], actions: vec![BindAction { name: "spawn-sh".into(), args: vec![Value::Str("echo hi".into())] }] };
        assert_eq!(summary(&sh), "sh: echo hi");
        let plain = Bind { key: "Mod+Q".into(), props: vec![], actions: vec![BindAction { name: "close-window".into(), args: vec![] }] };
        assert_eq!(summary(&plain), "close-window");
    }
}
