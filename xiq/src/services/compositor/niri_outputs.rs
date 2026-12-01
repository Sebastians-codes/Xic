//! niri outputs over IPC: the typed `Outputs` reply and the temporary output
//! configuration actions the Monitors page previews with.
//!
//! Pure JSON parsing/building ([`parse_outputs`], [`OutputAction::to_json`]) is
//! unit-tested against a captured live reply (`fixtures/outputs.json`) and the
//! exact request shapes from niri-ipc. The socket helpers ([`fetch_outputs`],
//! [`apply_output`]) use a short-lived connection, like `niri::Niri::action`.
//!
//! Temporary output actions are *not saved*: niri forgets them when the config
//! file next changes. Persisting an arrangement is `niri_cfg::upsert_host_output`.

// Service layer for the Monitors page (T3); built ahead of its consumer.
#![allow(dead_code)]

use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;

use serde_json::{json, Value};

use crate::services::niri_cfg::{Mode, ModeSetting, Transform, Vrr};

/// One available output mode. `refresh_rate` is in **millihertz** (niri's unit):
/// 165040 = 165.040 Hz.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputMode {
    pub width: u16,
    pub height: u16,
    pub refresh_rate: u32,
    pub is_preferred: bool,
}

impl OutputMode {
    /// Refresh in Hz (for display / config mode strings).
    pub fn refresh_hz(&self) -> f64 {
        self.refresh_rate as f64 / 1000.0
    }
    /// The config mode string `WxH@Hz` (3 decimals).
    pub fn to_config(&self) -> String {
        format!("{}x{}@{:.3}", self.width, self.height, self.refresh_hz())
    }
    /// As a config [`Mode`].
    pub fn to_mode(&self) -> Mode {
        Mode { width: self.width, height: self.height, refresh: Some(self.refresh_hz()) }
    }
}

/// The logical (compositor-space) output rectangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogicalOutput {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub scale: f64,
    pub transform: Transform,
}

/// A connected output as niri reports it.
#[derive(Clone, Debug, PartialEq)]
pub struct OutputInfo {
    /// Connector name (e.g. `eDP-2`, `HDMI-A-1`).
    pub name: String,
    pub make: String,
    pub model: String,
    pub serial: Option<String>,
    /// Physical size in millimetres, if known.
    pub physical_size: Option<(u32, u32)>,
    pub modes: Vec<OutputMode>,
    /// Index into `modes` of the current mode; `None` when disabled.
    pub current_mode: Option<usize>,
    pub is_custom_mode: bool,
    pub vrr_supported: bool,
    pub vrr_enabled: bool,
    /// `None` when the output is disabled / unmapped.
    pub logical: Option<LogicalOutput>,
}

impl OutputInfo {
    /// The make/model/serial identity used to key `host.kdl` output nodes
    /// (survives connector renumbering). Falls back to make/model without a
    /// serial, then to the connector name.
    pub fn identity(&self) -> String {
        if !self.make.is_empty() || !self.model.is_empty() {
            let mut s = format!("{} {}", self.make, self.model).trim().to_string();
            if let Some(serial) = &self.serial {
                if !serial.is_empty() {
                    s.push(' ');
                    s.push_str(serial);
                }
            }
            if !s.is_empty() {
                return s;
            }
        }
        self.name.clone()
    }
    /// The current mode, if the output is on.
    pub fn current(&self) -> Option<&OutputMode> {
        self.current_mode.and_then(|i| self.modes.get(i))
    }
    /// Whether the output is currently mapped (on).
    pub fn is_on(&self) -> bool {
        self.logical.is_some()
    }
}

/// Parse the `Outputs` map (`{connector: info, …}`) into typed outputs, sorted
/// by connector name. Pure; tested against a captured live reply.
pub fn parse_outputs(map: &Value) -> Vec<OutputInfo> {
    let mut out: Vec<OutputInfo> = map
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(_, v)| output_from(v))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Extract the outputs from a full `{"Ok":{"Outputs":{…}}}` reply.
pub fn outputs_from_reply(reply: &Value) -> Option<Vec<OutputInfo>> {
    Some(parse_outputs(reply.get("Ok")?.get("Outputs")?))
}

fn output_from(v: &Value) -> Option<OutputInfo> {
    let name = v["name"].as_str()?.to_string();
    let modes = v["modes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            Some(OutputMode {
                width: m["width"].as_u64()? as u16,
                height: m["height"].as_u64()? as u16,
                refresh_rate: m["refresh_rate"].as_u64()? as u32,
                is_preferred: m["is_preferred"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    let logical = v.get("logical").filter(|l| !l.is_null()).and_then(|l| {
        Some(LogicalOutput {
            x: l["x"].as_i64()? as i32,
            y: l["y"].as_i64()? as i32,
            width: l["width"].as_u64()? as u32,
            height: l["height"].as_u64()? as u32,
            scale: l["scale"].as_f64()?,
            transform: Transform::from_json(l["transform"].as_str()?)?,
        })
    });
    let physical_size = v.get("physical_size").filter(|p| !p.is_null()).and_then(|p| {
        let a = p.as_array()?;
        Some((a.first()?.as_u64()? as u32, a.get(1)?.as_u64()? as u32))
    });
    Some(OutputInfo {
        name,
        make: v["make"].as_str().unwrap_or_default().to_string(),
        model: v["model"].as_str().unwrap_or_default().to_string(),
        serial: v["serial"].as_str().map(str::to_string),
        physical_size,
        modes,
        current_mode: v["current_mode"].as_u64().map(|i| i as usize),
        is_custom_mode: v["is_custom_mode"].as_bool().unwrap_or(false),
        vrr_supported: v["vrr_supported"].as_bool().unwrap_or(false),
        vrr_enabled: v["vrr_enabled"].as_bool().unwrap_or(false),
        logical,
    })
}

// ------------------------------------------------------- temporary actions --

/// A scale to set: automatic or a specific factor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScaleSetting {
    Auto,
    Specific(f64),
}

/// A position to set: automatic or specific logical coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PositionSetting {
    Auto,
    Specific(i32, i32),
}

/// A temporary output configuration change (`niri msg output <name> <action>`).
#[derive(Clone, Debug, PartialEq)]
pub enum OutputAction {
    Off,
    On,
    Mode(ModeSetting),
    Scale(ScaleSetting),
    Transform(Transform),
    Position(PositionSetting),
    Vrr(Vrr),
}

impl OutputAction {
    /// The `OutputAction` JSON niri expects (externally-tagged enums).
    pub fn to_json(&self) -> Value {
        match self {
            OutputAction::Off => json!("Off"),
            OutputAction::On => json!("On"),
            OutputAction::Mode(m) => {
                let mode = match m {
                    ModeSetting::Auto => json!("Automatic"),
                    ModeSetting::Mode(m) => json!({ "Specific": { "width": m.width, "height": m.height, "refresh": m.refresh } }),
                };
                json!({ "Mode": { "mode": mode } })
            }
            OutputAction::Scale(s) => {
                let scale = match s {
                    ScaleSetting::Auto => json!("Automatic"),
                    ScaleSetting::Specific(f) => json!({ "Specific": f }),
                };
                json!({ "Scale": { "scale": scale } })
            }
            OutputAction::Transform(t) => json!({ "Transform": { "transform": t.to_json() } }),
            OutputAction::Position(p) => {
                let position = match p {
                    PositionSetting::Auto => json!("Automatic"),
                    PositionSetting::Specific(x, y) => json!({ "Specific": { "x": x, "y": y } }),
                };
                json!({ "Position": { "position": position } })
            }
            OutputAction::Vrr(v) => json!({ "Vrr": { "vrr": { "vrr": v.on, "on_demand": v.on_demand } } }),
        }
    }
    /// The full `{"Output":{"output":name,"action":…}}` request.
    pub fn request(&self, name: &str) -> Value {
        json!({ "Output": { "output": name, "action": self.to_json() } })
    }
}

/// Whether a temporary output change took effect now or is pending a connect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputApplied {
    Applied,
    OutputWasMissing,
}

// ------------------------------------------------------------------ socket --

/// The running niri's socket path from `$NIRI_SOCKET`, if set.
pub fn socket_path() -> Option<String> {
    std::env::var("NIRI_SOCKET").ok().filter(|s| !s.is_empty())
}

/// Send one request over a short-lived connection and read the JSON reply.
fn request(path: &str, req: &Value) -> io::Result<Value> {
    let mut s = UnixStream::connect(path)?;
    s.write_all(format!("{req}\n").as_bytes())?;
    let mut line = String::new();
    BufReader::new(s).read_line(&mut line)?;
    serde_json::from_str(&line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("niri reply: {e}")))
}

/// Fetch the connected outputs (read-only).
pub fn fetch_outputs(path: &str) -> io::Result<Vec<OutputInfo>> {
    let reply = request(path, &json!("Outputs"))?;
    outputs_from_reply(&reply).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("niri Outputs: {reply}")))
}

/// Apply a temporary output configuration change.
pub fn apply_output(path: &str, name: &str, action: &OutputAction) -> io::Result<OutputApplied> {
    let reply = request(path, &action.request(name))?;
    match reply.get("Ok").and_then(|o| o.get("OutputConfigChanged")).and_then(|v| v.as_str()) {
        Some("Applied") => Ok(OutputApplied::Applied),
        Some("OutputWasMissing") => Ok(OutputApplied::OutputWasMissing),
        _ => Err(io::Error::new(io::ErrorKind::InvalidData, format!("niri output {name}: {reply}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPLY: &str = include_str!("fixtures/outputs.json");

    fn outputs() -> Vec<OutputInfo> {
        let reply: Value = serde_json::from_str(REPLY).unwrap();
        outputs_from_reply(&reply).unwrap()
    }

    #[test]
    fn parses_captured_live_outputs() {
        let outs = outputs();
        assert_eq!(outs.len(), 2);
        // Sorted by connector name.
        assert_eq!(outs[0].name, "HDMI-A-1");
        assert_eq!(outs[1].name, "eDP-2");
        let edp = &outs[1];
        assert_eq!(edp.make, "AU Optronics");
        assert_eq!(edp.model, "0xC1A5");
        assert_eq!(edp.serial.as_deref(), Some("0x0000C1A5"));
        assert_eq!(edp.physical_size, Some((340, 220)));
        assert_eq!(edp.identity(), "AU Optronics 0xC1A5 0x0000C1A5");
        assert_eq!(edp.modes.len(), 3);
        assert_eq!(edp.current_mode, Some(1));
        let cur = edp.current().unwrap();
        assert_eq!((cur.width, cur.height, cur.refresh_rate), (2560, 1600, 165040));
        assert_eq!(cur.refresh_hz(), 165.040);
        assert_eq!(cur.to_config(), "2560x1600@165.040");
        assert!(edp.vrr_supported);
        assert!(!edp.vrr_enabled);
        let l = edp.logical.unwrap();
        assert_eq!((l.x, l.y, l.width, l.height), (1706, -1100, 2560, 1600));
        assert_eq!(l.scale, 1.0);
        assert_eq!(l.transform, Transform::Normal);
        assert!(edp.is_on());
        // The HDMI output's identity matches its host.kdl key.
        assert_eq!(outs[0].identity(), "Ancor Communications Inc ASUS VG278HV F9LMTF146155");
    }

    #[test]
    fn parses_a_disabled_output_with_nulls() {
        let reply: Value = serde_json::from_str(
            r#"{"Ok":{"Outputs":{"DP-1":{"name":"DP-1","make":"Dell","model":"U2412M","serial":null,"physical_size":null,"modes":[],"current_mode":null,"is_custom_mode":false,"vrr_supported":false,"vrr_enabled":false,"logical":null}}}}"#,
        )
        .unwrap();
        let outs = outputs_from_reply(&reply).unwrap();
        assert_eq!(outs.len(), 1);
        let o = &outs[0];
        assert_eq!(o.serial, None);
        assert_eq!(o.physical_size, None);
        assert_eq!(o.current_mode, None);
        assert_eq!(o.logical, None);
        assert!(!o.is_on());
        assert_eq!(o.current(), None);
        assert_eq!(o.identity(), "Dell U2412M");
    }

    #[test]
    fn action_json_shapes() {
        assert_eq!(OutputAction::Off.to_json(), json!("Off"));
        assert_eq!(OutputAction::On.to_json(), json!("On"));
        assert_eq!(
            OutputAction::Mode(ModeSetting::Mode(Mode { width: 2560, height: 1600, refresh: Some(165.04) })).to_json(),
            json!({ "Mode": { "mode": { "Specific": { "width": 2560, "height": 1600, "refresh": 165.04 } } } })
        );
        assert_eq!(OutputAction::Mode(ModeSetting::Auto).to_json(), json!({ "Mode": { "mode": "Automatic" } }));
        assert_eq!(
            OutputAction::Mode(ModeSetting::Mode(Mode { width: 1920, height: 1080, refresh: None })).to_json(),
            json!({ "Mode": { "mode": { "Specific": { "width": 1920, "height": 1080, "refresh": null } } } })
        );
        assert_eq!(OutputAction::Scale(ScaleSetting::Specific(1.5)).to_json(), json!({ "Scale": { "scale": { "Specific": 1.5 } } }));
        assert_eq!(OutputAction::Scale(ScaleSetting::Auto).to_json(), json!({ "Scale": { "scale": "Automatic" } }));
        assert_eq!(OutputAction::Transform(Transform::Rot90).to_json(), json!({ "Transform": { "transform": "90" } }));
        assert_eq!(OutputAction::Transform(Transform::Flipped90).to_json(), json!({ "Transform": { "transform": "Flipped90" } }));
        assert_eq!(
            OutputAction::Position(PositionSetting::Specific(100, -200)).to_json(),
            json!({ "Position": { "position": { "Specific": { "x": 100, "y": -200 } } } })
        );
        assert_eq!(OutputAction::Position(PositionSetting::Auto).to_json(), json!({ "Position": { "position": "Automatic" } }));
        assert_eq!(
            OutputAction::Vrr(Vrr { on: true, on_demand: true }).to_json(),
            json!({ "Vrr": { "vrr": { "vrr": true, "on_demand": true } } })
        );
    }

    #[test]
    fn request_envelope() {
        let req = OutputAction::Scale(ScaleSetting::Specific(1.0)).request("eDP-2");
        assert_eq!(req, json!({ "Output": { "output": "eDP-2", "action": { "Scale": { "scale": { "Specific": 1.0 } } } } }));
    }

    #[test]
    fn reply_applied_variants() {
        // The socket helpers parse these; exercise the same extraction here.
        let applied: Value = serde_json::from_str(r#"{"Ok":{"OutputConfigChanged":"Applied"}}"#).unwrap();
        let missing: Value = serde_json::from_str(r#"{"Ok":{"OutputConfigChanged":"OutputWasMissing"}}"#).unwrap();
        let err: Value = serde_json::from_str(r#"{"Err":"no such output"}"#).unwrap();
        assert_eq!(applied["Ok"]["OutputConfigChanged"].as_str(), Some("Applied"));
        assert_eq!(missing["Ok"]["OutputConfigChanged"].as_str(), Some("OutputWasMissing"));
        assert!(err.get("Ok").is_none());
    }
}
