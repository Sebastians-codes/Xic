//! niri backend: one `$NIRI_SOCKET` connection in `EventStream` mode.
//!
//! niri pushes the full state up front (`WorkspacesChanged`, `WindowsChanged`)
//! and incremental events after, so we never poll or spawn `niri msg`.
//! Actions go over a short-lived second connection.

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::net::UnixStream;

use serde_json::{json, Value};

use super::{Backend, CompState, Lines, Workspace};

pub struct Niri {
    path: String,
    stream: UnixStream,
    lines: Lines,
    model: Model,
    state: CompState,
}

impl Niri {
    pub fn connect(path: &str) -> io::Result<Self> {
        let mut stream = UnixStream::connect(path)?;
        stream.write_all(b"\"EventStream\"\n")?;
        stream.set_nonblocking(true)?;
        Ok(Self {
            path: path.to_string(),
            stream,
            lines: Lines::default(),
            model: Model::default(),
            state: CompState::default(),
        })
    }
}

impl Niri {
    /// Send one request over a short-lived connection; log a non-Ok reply.
    fn action(&self, req: Value) {
        let send = || -> io::Result<String> {
            let mut s = UnixStream::connect(&self.path)?;
            s.write_all(format!("{req}\n").as_bytes())?;
            let mut reply = String::new();
            BufReader::new(s).read_line(&mut reply)?;
            Ok(reply)
        };
        match send() {
            Ok(r) if r.contains("\"Ok\"") => {}
            Ok(r) => eprintln!("xiq: niri {req}: {}", r.trim()),
            Err(e) => eprintln!("xiq: niri {req}: {e}"),
        }
    }
}

impl Backend for Niri {
    fn name(&self) -> &'static str {
        "niri"
    }

    fn fd(&self) -> RawFd {
        self.stream.as_raw_fd()
    }

    fn on_readable(&mut self) -> io::Result<bool> {
        for line in self.lines.drain(&mut self.stream)? {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                self.model.apply(&v);
            }
        }
        let next = self.model.state();
        let changed = next != self.state;
        self.state = next;
        Ok(changed)
    }

    fn state(&self) -> &CompState {
        &self.state
    }

    fn focus_window(&self, id: &str) {
        let Ok(id) = id.parse::<u64>() else { return };
        self.action(json!({ "Action": { "FocusWindow": { "id": id } } }));
    }

    fn window_action(&self, id: &str, a: super::WinAction) {
        use super::WinAction;
        let Ok(id) = id.parse::<u64>() else { return };
        self.action(match a {
            WinAction::Close => json!({ "Action": { "CloseWindow": { "id": id } } }),
            WinAction::Fullscreen => json!({ "Action": { "FullscreenWindow": { "id": id } } }),
            WinAction::ToggleFloating => json!({ "Action": { "ToggleWindowFloating": { "id": id } } }),
            WinAction::MoveToMonitor(output) => json!({ "Action": { "MoveWindowToMonitor": { "id": id, "output": output } } }),
        });
    }

    fn focus_workspace(&self, id: i64) {
        // By id: `focus-workspace N` on the CLI means *index*, not id.
        self.action(json!({ "Action": { "FocusWorkspace": { "reference": { "Id": id } } } }));
    }
}

/// niri's state as mirrored from the event stream. Pure, so it is unit
/// tested against captured JSON.
#[derive(Default)]
pub struct Model {
    workspaces: BTreeMap<i64, Workspace>,
    /// Workspace with keyboard focus (its output is the focused output).
    focused_ws: Option<i64>,
    windows: BTreeMap<i64, Win>,
}

/// A window as niri reports it. `seen` orders windows by last focus: niri's
/// `focus_timestamp` at first, then a counter bumped on every focus change.
#[derive(Clone, Debug, Default)]
struct Win {
    title: String,
    app_id: String,
    ws: Option<i64>,
    focused: bool,
    seen: u128,
    floating: bool,
    rect: Option<[i32; 4]>,
}

/// A window's `layout` -> its rect in the workspace view (floating only:
/// niri gives tiled windows no view position).
fn rect_from(layout: &Value) -> Option<[i32; 4]> {
    let p = layout["tile_pos_in_workspace_view"].as_array()?;
    let s = layout["tile_size"].as_array()?;
    Some([p.first()?.as_f64()? as i32, p.get(1)?.as_f64()? as i32, s.first()?.as_f64()? as i32, s.get(1)?.as_f64()? as i32])
}

fn ws_from(v: &Value) -> Option<Workspace> {
    let id = v["id"].as_i64()?;
    let idx = v["idx"].as_i64().unwrap_or(id);
    Some(Workspace {
        id,
        idx,
        // (Unnamed stays "": niri's spare workspace must stay telling apart.)
        name: v["name"].as_str().map(str::to_string).unwrap_or_default(),
        // Workspaces without an output (all monitors unplugged) never show.
        output: v["output"].as_str().unwrap_or_default().to_string(),
        active: v["is_active"].as_bool().unwrap_or(false),
        urgent: v["is_urgent"].as_bool().unwrap_or(false),
    })
}

impl Model {
    pub fn apply(&mut self, ev: &Value) {
        let Some((kind, body)) = ev.as_object().and_then(|o| o.iter().next()) else { return };
        match kind.as_str() {
            "WorkspacesChanged" => {
                self.focused_ws = body["workspaces"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|w| w["is_focused"].as_bool() == Some(true))
                    .and_then(|w| w["id"].as_i64());
                self.workspaces = body["workspaces"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(ws_from)
                    .map(|w| (w.id, w))
                    .collect();
            }
            "WorkspaceActivated" => {
                let Some(id) = body["id"].as_i64() else { return };
                if body["focused"].as_bool() == Some(true) {
                    self.focused_ws = Some(id);
                }
                let Some(out) = self.workspaces.get(&id).map(|w| w.output.clone()) else { return };
                // Exactly one active workspace per output.
                for w in self.workspaces.values_mut().filter(|w| w.output == out) {
                    w.active = w.id == id;
                }
            }
            "WorkspaceUrgencyChanged" => {
                if let (Some(id), Some(u)) = (body["id"].as_i64(), body["urgent"].as_bool()) {
                    if let Some(w) = self.workspaces.get_mut(&id) {
                        w.urgent = u;
                    }
                }
            }
            "WindowsChanged" => {
                self.windows = body["windows"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|w| Some((w["id"].as_i64()?, win_from(w))))
                    .collect();
                // The focused window is the most recent, whatever the
                // timestamps say (they may be missing).
                let seen = self.next_seen();
                if let Some(w) = self.windows.values_mut().find(|w| w.focused) {
                    w.seen = seen;
                }
            }
            "WindowOpenedOrChanged" => {
                let w = &body["window"];
                let Some(id) = w["id"].as_i64() else { return };
                let mut win = win_from(w);
                if win.focused {
                    self.windows.values_mut().for_each(|x| x.focused = false);
                    win.seen = self.next_seen();
                } else if let Some(old) = self.windows.get(&id) {
                    win.seen = old.seen.max(win.seen);
                }
                self.windows.insert(id, win);
            }
            "WindowLayoutsChanged" => {
                // [[id, layout], ...]: windows moved / resized.
                for ch in body["changes"].as_array().into_iter().flatten() {
                    if let (Some(id), Some(layout)) = (ch.get(0).and_then(|v| v.as_i64()), ch.get(1)) {
                        if let Some(w) = self.windows.get_mut(&id) {
                            w.rect = rect_from(layout);
                        }
                    }
                }
            }
            "WindowClosed" => {
                if let Some(id) = body["id"].as_i64() {
                    self.windows.remove(&id);
                }
            }
            "WindowFocusChanged" => {
                let id = body["id"].as_i64();
                let seen = self.next_seen();
                for (wid, w) in self.windows.iter_mut() {
                    w.focused = Some(*wid) == id;
                    if w.focused {
                        w.seen = seen;
                    }
                }
            }
            _ => {}
        }
    }

    fn next_seen(&self) -> u128 {
        self.windows.values().map(|w| w.seen).max().unwrap_or(0) + 1
    }

    pub fn state(&self) -> CompState {
        let mut wins: Vec<(&i64, &Win)> = self.windows.iter().collect();
        wins.sort_by(|a, b| b.1.seen.cmp(&a.1.seen).then(a.0.cmp(b.0)));
        let ws_name = |id: Option<i64>| id.and_then(|i| self.workspaces.get(&i)).map(|w| if w.name.is_empty() { w.idx.to_string() } else { w.name.clone() }).unwrap_or_default();
        let focused_output = self
            .focused_ws
            .and_then(|i| self.workspaces.get(&i))
            .map(|w| w.output.clone())
            .unwrap_or_default();
        let mut s = CompState {
            workspaces: self.workspaces.values().filter(|w| !w.output.is_empty()).cloned().collect(),
            title: self.windows.values().find(|w| w.focused).map(|w| w.title.clone()).unwrap_or_default(),
            windows: wins
                .into_iter()
                .map(|(id, w)| super::Window {
                    id: id.to_string(),
                    title: w.title.clone(),
                    app_id: w.app_id.clone(),
                    workspace: ws_name(w.ws),
                    ws_id: w.ws,
                    focused: w.focused,
                    floating: w.floating,
                    rect: w.rect,
                    minimized: false,
                })
                .collect(),
            focused_output,
            fullscreen: false,
            floats: None,
        };
        s.sort();
        s
    }
}

fn win_from(w: &Value) -> Win {
    let ts = &w["focus_timestamp"];
    Win {
        title: w["title"].as_str().unwrap_or_default().to_string(),
        app_id: w["app_id"].as_str().unwrap_or_default().to_string(),
        ws: w["workspace_id"].as_i64(),
        focused: w["is_focused"].as_bool().unwrap_or(false),
        seen: ts["secs"].as_u64().unwrap_or(0) as u128 * 1_000_000_000 + ts["nanos"].as_u64().unwrap_or(0) as u128,
        floating: w["is_floating"].as_bool().unwrap_or(false),
        rect: rect_from(&w["layout"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(m: &mut Model, s: &str) {
        m.apply(&serde_json::from_str(s).unwrap());
    }

    fn model() -> Model {
        let mut m = Model::default();
        // Shapes captured from a live `EventStream`.
        feed(&mut m, r#"{"Ok":"Handled"}"#);
        feed(
            &mut m,
            r#"{"WorkspacesChanged":{"workspaces":[
            {"id":6,"idx":1,"name":"6","output":"OUT-A","is_urgent":false,"is_active":true,"is_focused":true,"active_window_id":8},
            {"id":12,"idx":2,"name":null,"output":"OUT-A","is_urgent":false,"is_active":false,"is_focused":false,"active_window_id":null},
            {"id":1,"idx":1,"name":"1","output":"OUT-B","is_urgent":false,"is_active":true,"is_focused":false,"active_window_id":6}]}}"#,
        );
        feed(
            &mut m,
            r#"{"WindowsChanged":{"windows":[
            {"id":8,"title":"term","app_id":"ghostty","workspace_id":6,"is_focused":true},
            {"id":6,"title":"steam","app_id":"steam","workspace_id":1,"is_focused":false}]}}"#,
        );
        m
    }

    #[test]
    fn initial_state_per_output_and_title() {
        let s = model().state();
        let hdmi: Vec<_> = s.on_output("OUT-A").map(|w| (w.name.as_str(), w.active)).collect();
        assert_eq!(hdmi, [("6", true), ("", false)], "ordered by idx; unnamed stays unnamed");
        assert_eq!(s.title, "term");
    }

    #[test]
    fn activation_is_exclusive_per_output() {
        let mut m = model();
        feed(&mut m, r#"{"WorkspaceActivated":{"id":12,"focused":true}}"#);
        let s = m.state();
        let act: Vec<_> = s.on_output("OUT-A").map(|w| w.active).collect();
        assert_eq!(act, [false, true]);
        assert!(s.on_output("OUT-B").next().unwrap().active, "other output untouched");
    }

    #[test]
    fn focus_and_title_changes() {
        let mut m = model();
        feed(&mut m, r#"{"WindowFocusChanged":{"id":6}}"#);
        assert_eq!(m.state().title, "steam");
        feed(&mut m, r#"{"WindowOpenedOrChanged":{"window":{"id":6,"title":"Steam - Library","is_focused":true}}}"#);
        assert_eq!(m.state().title, "Steam - Library");
        feed(&mut m, r#"{"WindowFocusChanged":{"id":null}}"#);
        assert_eq!(m.state().title, "");
    }

    #[test]
    fn windows_in_focus_order_and_focused_output() {
        let mut m = model();
        let s = m.state();
        assert_eq!(s.focused_output, "OUT-A", "workspace 6 has focus");
        assert_eq!(s.windows[0].title, "term", "focused first");
        assert_eq!((s.windows[0].app_id.as_str(), s.windows[0].workspace.as_str()), ("ghostty", "6"));
        // Focus steam: it moves to the front, term second.
        feed(&mut m, r#"{"WindowFocusChanged":{"id":6}}"#);
        let order: Vec<_> = m.state().windows.iter().map(|w| w.title.clone()).collect();
        assert_eq!(order, ["steam", "term"]);
        // Focus moves to OUT-B's workspace.
        feed(&mut m, r#"{"WorkspaceActivated":{"id":1,"focused":true}}"#);
        assert_eq!(m.state().focused_output, "OUT-B");
    }

    #[test]
    fn urgency() {
        let mut m = model();
        feed(&mut m, r#"{"WorkspaceUrgencyChanged":{"id":12,"urgent":true}}"#);
        assert!(m.state().workspaces.iter().any(|w| w.id == 12 && w.urgent));
    }
}
