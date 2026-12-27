//! Hyprland backend: `.socket2.sock` streams `EVENT>>DATA` lines; on any
//! relevant event we re-query the authoritative state over `.socket.sock`
//! (`j/workspaces`, `j/monitors`, `j/activewindow`) — once per drained batch,
//! so a burst of events costs one refresh.
//!
//! Sockets live in `$XDG_RUNTIME_DIR/hypr/<sig>/` (Hyprland >= 0.40) or
//! `/tmp/hypr/<sig>/` (older).

use std::collections::BTreeSet;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;

use serde_json::Value;

use super::{Backend, CompState, Lines, Workspace};

pub struct Hyprland {
    dir: PathBuf,
    events: UnixStream,
    lines: Lines,
    /// Workspace ids flagged by `urgent>>` until they are next shown.
    urgent: BTreeSet<i64>,
    state: CompState,
}

fn socket_dir(sig: &str) -> Option<PathBuf> {
    let mut cands = Vec::new();
    if let Ok(rt) = std::env::var("XDG_RUNTIME_DIR") {
        cands.push(PathBuf::from(rt).join("hypr").join(sig));
    }
    cands.push(PathBuf::from("/tmp/hypr").join(sig));
    cands.into_iter().find(|d| d.join(".socket2.sock").exists())
}

impl Hyprland {
    pub fn connect(sig: &str) -> io::Result<Self> {
        let dir = socket_dir(sig)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no .socket2.sock for this instance"))?;
        let events = UnixStream::connect(dir.join(".socket2.sock"))?;
        events.set_nonblocking(true)?;
        let mut me = Self { dir, events, lines: Lines::default(), urgent: BTreeSet::new(), state: CompState::default() };
        me.refresh();
        Ok(me)
    }

    /// One request/reply on the command socket (Hyprland closes it after).
    fn request(&self, cmd: &str) -> io::Result<String> {
        let mut s = UnixStream::connect(self.dir.join(".socket.sock"))?;
        s.write_all(cmd.as_bytes())?;
        let mut out = String::new();
        s.read_to_string(&mut out)?;
        Ok(out)
    }

    fn query(&self, what: &str) -> Value {
        self.request(&format!("j/{what}"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or(Value::Null)
    }

    /// Re-read the full state; returns true if it changed.
    fn refresh(&mut self) -> bool {
        let next = build(
            &self.query("workspaces"),
            &self.query("monitors"),
            &self.query("activewindow"),
            &self.query("clients"),
            &mut self.urgent,
        );
        let changed = next != self.state;
        self.state = next;
        changed
    }

    /// `urgent>>ADDR`: find the window's workspace via `j/clients`.
    fn mark_urgent(&mut self, addr: &str) {
        if let Some(id) = workspace_of(&self.query("clients"), addr) {
            self.urgent.insert(id);
        }
    }
}

/// Events after which the bar's state may have changed.
fn relevant(event: &str) -> bool {
    const PREFIXES: [&str; 12] = [
        "workspace",
        "focusedmon",
        "activewindow",
        "createworkspace",
        "destroyworkspace",
        "moveworkspace",
        "renameworkspace",
        "monitor",
        "windowtitle",
        "closewindow",
        "activespecial",
        "urgent",
    ];
    PREFIXES.iter().any(|p| event.starts_with(p))
}

impl Backend for Hyprland {
    fn name(&self) -> &'static str {
        "hyprland"
    }

    fn fd(&self) -> RawFd {
        self.events.as_raw_fd()
    }

    fn on_readable(&mut self) -> io::Result<bool> {
        let mut dirty = false;
        for line in self.lines.drain(&mut self.events)? {
            let (event, data) = line.split_once(">>").unwrap_or((line.as_str(), ""));
            if event == "urgent" {
                self.mark_urgent(data);
            }
            dirty |= relevant(event);
        }
        Ok(dirty && self.refresh())
    }

    fn state(&self) -> &CompState {
        &self.state
    }

    fn window_action(&self, id: &str, a: super::WinAction) {
        use super::WinAction;
        let addr = format!("0x{}", id.trim_start_matches("0x"));
        let cmd = match a {
            WinAction::Close => format!("dispatch closewindow address:{addr}"),
            WinAction::ToggleFloating => format!("dispatch togglefloating address:{addr}"),
            WinAction::MoveToMonitor(m) => format!("dispatch movewindow mon:{m},address:{addr}"),
            WinAction::Fullscreen => {
                // (Acts on the focused window: focus it first.)
                self.focus_window(id);
                "dispatch fullscreen 0".to_string()
            }
        };
        if let Err(e) = self.request(&cmd) {
            eprintln!("xiq: hyprland window action: {e}");
        }
    }

    fn focus_window(&self, id: &str) {
        let addr = format!("0x{}", id.trim_start_matches("0x"));
        // Lua-config Hyprland evaluates dispatch arguments as Lua; classic
        // Hyprland takes `focuswindow address:..`. Try Lua first, then classic.
        let lua = format!("dispatch hl.dsp.focus({{ window = \"address:{addr}\" }})");
        if self.request(&lua).is_ok_and(|r| r.trim() == "ok") {
            return;
        }
        match self.request(&format!("dispatch focuswindow address:{addr}")) {
            Ok(r) if r.trim() == "ok" => {}
            Ok(r) => eprintln!("xiq: hyprland focus window: {}", r.trim()),
            Err(e) => eprintln!("xiq: hyprland focus window: {e}"),
        }
    }

    fn focus_workspace(&self, id: i64) {
        match self.request(&format!("dispatch workspace {id}")) {
            Ok(r) if r.trim() == "ok" => {}
            Ok(r) => eprintln!("xiq: hyprland dispatch workspace: {}", r.trim()),
            Err(e) => eprintln!("xiq: hyprland dispatch workspace: {e}"),
        }
    }
}

/// Build the neutral state from `j/workspaces`, `j/monitors`,
/// `j/activewindow`. Workspaces now visible drop their urgent flag. Pure.
pub fn build(workspaces: &Value, monitors: &Value, active: &Value, clients: &Value, urgent: &mut BTreeSet<i64>) -> CompState {
    let visible: BTreeSet<i64> = monitors
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["activeWorkspace"]["id"].as_i64())
        .collect();
    urgent.retain(|id| !visible.contains(id));
    let mut s = CompState {
        fullscreen: false,
        floats: None,
        workspaces: workspaces
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|w| {
                let id = w["id"].as_i64()?;
                if id < 0 {
                    return None; // special (scratchpad) workspaces
                }
                Some(Workspace {
                    id,
                    idx: id,
                    name: w["name"].as_str().map(str::to_string).unwrap_or_else(|| id.to_string()),
                    output: w["monitor"].as_str().unwrap_or_default().to_string(),
                    active: visible.contains(&id),
                    urgent: urgent.contains(&id),
                })
            })
            .collect(),
        title: active["title"].as_str().unwrap_or_default().to_string(),
        windows: windows(clients),
        focused_output: monitors
            .as_array()
            .into_iter()
            .flatten()
            .find(|m| m["focused"].as_bool() == Some(true))
            .and_then(|m| m["name"].as_str())
            .unwrap_or_default()
            .to_string(),
    };
    s.sort();
    s
}

/// Mapped, visible clients, most recently focused first (Hyprland's
/// `focusHistoryID`: 0 = focused now, -1 = never focused -> last).
fn windows(clients: &Value) -> Vec<super::Window> {
    let mut v: Vec<(i64, super::Window)> = clients
        .as_array()
        .into_iter()
        .flatten()
        .filter(|c| c["mapped"].as_bool() != Some(false) && c["hidden"].as_bool() != Some(true))
        .filter_map(|c| {
            let hist = c["focusHistoryID"].as_i64().unwrap_or(-1);
            Some((
                if hist < 0 { i64::MAX } else { hist },
                super::Window {
                    id: c["address"].as_str()?.to_string(),
                    title: c["title"].as_str().unwrap_or_default().to_string(),
                    app_id: c["class"].as_str().unwrap_or_default().to_string(),
                    workspace: c["workspace"]["name"].as_str().unwrap_or_default().to_string(),
                    ws_id: c["workspace"]["id"].as_i64(),
                    focused: hist == 0,
                    floating: c["floating"].as_bool().unwrap_or(false),
                    // (Global coordinates; the output's offset isn't known
                    // here, so floating windows count as covering.)
                    rect: None,
                    minimized: false,
                },
            ))
        })
        .collect();
    v.sort_by_key(|(h, _)| *h);
    v.into_iter().map(|(_, w)| w).collect()
}

/// Workspace id of the client at `addr` (event form, without `0x`).
fn workspace_of(clients: &Value, addr: &str) -> Option<i64> {
    let want = format!("0x{}", addr.trim_start_matches("0x"));
    clients
        .as_array()?
        .iter()
        .find(|c| c["address"].as_str() == Some(want.as_str()))
        .and_then(|c| c["workspace"]["id"].as_i64())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Value {
        serde_json::from_str(s).unwrap()
    }

    // Shapes from `hyprctl -j workspaces|monitors|activewindow|clients`.
    const WS: &str = r#"[
        {"id":1,"name":"1","monitor":"OUT-A","monitorID":0,"windows":2},
        {"id":3,"name":"3","monitor":"OUT-A","monitorID":0,"windows":1},
        {"id":2,"name":"2","monitor":"OUT-B","monitorID":1,"windows":0},
        {"id":-98,"name":"special:magic","monitor":"OUT-A","monitorID":0,"windows":1}]"#;
    const MON: &str = r#"[
        {"id":0,"name":"OUT-A","activeWorkspace":{"id":3,"name":"3"},"focused":true},
        {"id":1,"name":"OUT-B","activeWorkspace":{"id":2,"name":"2"},"focused":false}]"#;

    #[test]
    fn builds_per_output_active_and_title() {
        let mut urgent = BTreeSet::new();
        let s = build(&v(WS), &v(MON), &v(r#"{"address":"0xabc","title":"nvim"}"#), &v("[]"), &mut urgent);
        let a: Vec<_> = s.on_output("OUT-A").map(|w| (w.id, w.active)).collect();
        assert_eq!(a, [(1, false), (3, true)], "special workspace filtered, sorted");
        assert_eq!(s.on_output("OUT-B").count(), 1);
        assert_eq!(s.title, "nvim");
    }

    #[test]
    fn empty_activewindow_is_no_title() {
        let s = build(&v(WS), &v(MON), &v("{}"), &v("[]"), &mut BTreeSet::new());
        assert_eq!(s.title, "");
    }

    #[test]
    fn urgent_until_shown() {
        let mut urgent = BTreeSet::from([1, 3]);
        let s = build(&v(WS), &v(MON), &v("{}"), &v("[]"), &mut urgent);
        assert!(s.workspaces.iter().any(|w| w.id == 1 && w.urgent));
        assert!(!urgent.contains(&3), "visible workspace clears urgency");
    }

    #[test]
    fn windows_by_focus_history_and_focused_monitor() {
        let clients = v(r#"[
            {"address":"0xa","title":"older","class":"x","workspace":{"id":1,"name":"1"},"focusHistoryID":2,"mapped":true,"hidden":false},
            {"address":"0xb","title":"now","class":"ghostty","workspace":{"id":3,"name":"3"},"focusHistoryID":0,"mapped":true,"hidden":false},
            {"address":"0xc","title":"never","class":"y","workspace":{"id":1,"name":"1"},"focusHistoryID":-1,"mapped":true,"hidden":false},
            {"address":"0xd","title":"hidden","class":"z","workspace":{"id":1,"name":"1"},"focusHistoryID":1,"mapped":true,"hidden":true}]"#);
        let s = build(&v(WS), &v(MON), &v("{}"), &clients, &mut BTreeSet::new());
        let order: Vec<_> = s.windows.iter().map(|w| w.title.as_str()).collect();
        assert_eq!(order, ["now", "older", "never"], "hidden dropped, never-focused last");
        assert!(s.windows[0].focused);
        assert_eq!(s.focused_output, "OUT-A");
    }

    #[test]
    fn urgent_address_lookup() {
        let clients = v(r#"[{"address":"0x5a1","workspace":{"id":3,"name":"3"}}]"#);
        assert_eq!(workspace_of(&clients, "5a1"), Some(3));
        assert_eq!(workspace_of(&clients, "zzz"), None);
    }

    #[test]
    fn relevant_events() {
        assert!(relevant("workspacev2"));
        assert!(relevant("activewindow"));
        assert!(!relevant("submap"));
    }
}
