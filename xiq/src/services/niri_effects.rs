//! niri Effects (blur, window opacity, corner radius) and Layout (gaps, column
//! widths) models for the settings pages (T6): read the current values from the
//! merged config, and render the managed overrides written to settings.kdl.
//! Pure logic over [`crate::services::niri_cfg`].
//!
//! Merge semantics (researched, niri wiki Window-Rules / Include / Layout):
//! * `blur` is a regular section, merged property-wise; `blur { off; }` disables
//!   it. A later settings.kdl blur overrides the config's parameters.
//! * `window-rule` sections accumulate in order; a later rule overrides an
//!   earlier property for matching windows but cannot unset it. So an opacity
//!   override must carry the config's `exclude` list, or it would also apply to
//!   the windows the config keeps opaque. The override rules replicate
//!   `match is-active=…` + the exclusions + the new opacity.
//! * `layout` merges property-wise, but `preset-column-widths` and
//!   `default-column-width` are replaced wholesale (non-merging). The Layout
//!   page writes only gaps / preset / default — never focus-ring / border /
//!   shadow, which the Theme page owns through xiq.kdl.

use std::path::Path;

use crate::services::niri_cfg::{self, FlatNode, Section, Value};

// ----------------------------------------------------------------- effects --

/// The Effects page's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Effects {
    pub blur_on: bool,
    pub passes: u32,
    pub offset: f64,
    pub noise: f64,
    pub saturation: f64,
    pub opacity_active: f64,
    pub opacity_inactive: f64,
    /// app-id regexes kept opaque (carried into the override rules).
    pub exclusions: Vec<String>,
    pub corner_radius: f64,
}

impl Default for Effects {
    fn default() -> Self {
        Self { blur_on: true, passes: 3, offset: 4.0, noise: 0.03, saturation: 1.2, opacity_active: 0.95, opacity_inactive: 0.90, exclusions: Vec::new(), corner_radius: 20.0 }
    }
}

/// A column width: a proportion of the output or fixed logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Width {
    Proportion(f64),
    Fixed(i32),
}

/// The Layout page's settings (gaps and column widths only).
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub gaps: f64,
    pub presets: Vec<Width>,
    /// None = windows decide their own width (`default-column-width {}`).
    pub default: Option<Width>,
}

impl Default for Layout {
    fn default() -> Self {
        Self { gaps: 4.0, presets: vec![Width::Proportion(0.33333), Width::Proportion(0.5), Width::Proportion(0.66667), Width::Proportion(1.0)], default: Some(Width::Proportion(0.5)) }
    }
}

// -------------------------------------------------------------------- read --

fn arg_f64(s: &Section) -> Option<f64> {
    s.args.first().and_then(|v| v.as_f64())
}

/// Read the current effects from positionally-merged nodes (later wins).
pub fn read_effects(flat: &[FlatNode]) -> Effects {
    let mut e = Effects::default();
    for f in flat {
        match f.node.name.as_str() {
            "blur" => {
                let s = niri_cfg::section(&f.node);
                e.blur_on = s.child("off").is_none();
                if let Some(p) = s.child("passes").and_then(arg_f64) {
                    e.passes = p.max(0.0) as u32;
                }
                if let Some(o) = s.child("offset").and_then(arg_f64) {
                    e.offset = o;
                }
                if let Some(n) = s.child("noise").and_then(arg_f64) {
                    e.noise = n;
                }
                if let Some(sa) = s.child("saturation").and_then(arg_f64) {
                    e.saturation = sa;
                }
            }
            "window-rule" => {
                let s = niri_cfg::section(&f.node);
                // Every window's: a rule that matches some (games) is not it.
                let radius = s.child("geometry-corner-radius").and_then(arg_f64);
                if let Some(r) = radius.filter(|_| s.child("match").is_none()) {
                    e.corner_radius = r;
                }
                // An opacity rule matches is-active=true/false.
                let active = s.children.iter().filter(|c| c.name == "match").find_map(|m| m.prop("is-active").and_then(|v| v.as_bool()));
                if let Some(act) = active {
                    if let Some(op) = s.child("opacity").and_then(arg_f64) {
                        let excl: Vec<String> = s.children.iter().filter(|c| c.name == "exclude").filter_map(|x| x.prop("app-id").and_then(|v| v.as_str()).map(str::to_string)).collect();
                        if act {
                            e.opacity_active = op;
                            e.exclusions = excl;
                        } else {
                            e.opacity_inactive = op;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    e
}

fn width_from(s: &Section) -> Option<Width> {
    match s.name.as_str() {
        "proportion" => arg_f64(s).map(Width::Proportion),
        "fixed" => s.args.first().and_then(|v| v.as_i64()).map(|n| Width::Fixed(n as i32)),
        _ => None,
    }
}

/// Read the current layout (gaps / preset / default) from merged nodes.
pub fn read_layout(flat: &[FlatNode]) -> Layout {
    let mut l = Layout::default();
    for f in flat {
        if f.node.name != "layout" {
            continue;
        }
        let s = niri_cfg::section(&f.node);
        if let Some(g) = s.child("gaps").and_then(arg_f64) {
            l.gaps = g;
        }
        if let Some(p) = s.child("preset-column-widths") {
            let ws: Vec<Width> = p.children.iter().filter_map(width_from).collect();
            if !ws.is_empty() {
                l.presets = ws;
            }
        }
        if let Some(d) = s.child("default-column-width") {
            l.default = d.children.iter().find_map(width_from);
        }
    }
    l
}

/// Read effects from the config chain (IO).
pub fn load_effects(niri_dir: &Path) -> std::io::Result<Effects> {
    Ok(read_effects(&niri_cfg::flatten_includes(&niri_dir.join("config.kdl"))?))
}

/// Read layout from the config chain (IO).
pub fn load_layout(niri_dir: &Path) -> std::io::Result<Layout> {
    Ok(read_layout(&niri_cfg::flatten_includes(&niri_dir.join("config.kdl"))?))
}

// ------------------------------------------------------------------ render --

fn leaf(name: &str, args: Vec<Value>) -> Section {
    Section { name: name.to_string(), args, props: Vec::new(), children: Vec::new() }
}

fn width_section(w: Width) -> Section {
    match w {
        Width::Proportion(p) => leaf("proportion", vec![Value::Float(p)]),
        Width::Fixed(n) => leaf("fixed", vec![Value::Int(n as i64)]),
    }
}

/// The managed settings.kdl sections for the effects (blur + window rules).
pub fn effects_sections(e: &Effects) -> Vec<Section> {
    let blur = if e.blur_on {
        Section { name: "blur".into(), args: vec![], props: vec![], children: vec![leaf("passes", vec![Value::Int(e.passes as i64)]), leaf("offset", vec![Value::Float(e.offset)]), leaf("noise", vec![Value::Float(e.noise)]), leaf("saturation", vec![Value::Float(e.saturation)])] }
    } else {
        Section { name: "blur".into(), args: vec![], props: vec![], children: vec![leaf("off", vec![])] }
    };
    let opacity_rule = |active: bool, op: f64| {
        let mut children = vec![Section { name: "match".into(), args: vec![], props: vec![("is-active".to_string(), Value::Bool(active))], children: vec![] }];
        for pat in &e.exclusions {
            children.push(Section { name: "exclude".into(), args: vec![], props: vec![("app-id".to_string(), Value::Str(pat.clone()))], children: vec![] });
        }
        children.push(leaf("opacity", vec![Value::Float(op)]));
        Section { name: "window-rule".into(), args: vec![], props: vec![], children }
    };
    let radius = Section { name: "window-rule".into(), args: vec![], props: vec![], children: vec![leaf("geometry-corner-radius", vec![Value::Float(e.corner_radius)]), leaf("clip-to-geometry", vec![Value::Bool(true)])] };
    vec![blur, opacity_rule(true, e.opacity_active), opacity_rule(false, e.opacity_inactive), radius]
}

/// The managed settings.kdl layout section (gaps / preset / default only).
pub fn layout_section(l: &Layout) -> Section {
    let presets = Section { name: "preset-column-widths".into(), args: vec![], props: vec![], children: l.presets.iter().map(|w| width_section(*w)).collect() };
    let default = Section { name: "default-column-width".into(), args: vec![], props: vec![], children: l.default.map(width_section).into_iter().collect() };
    Section { name: "layout".into(), args: vec![], props: vec![], children: vec![leaf("gaps", vec![Value::Float(l.gaps)]), presets, default] }
}

/// Write the effects overrides (validated, preserves other sections).
pub fn write_effects(niri_dir: &Path, e: &Effects) -> Result<(), String> {
    niri_cfg::apply_sections(niri_dir, &["blur", "window-rule"], &effects_sections(e))
}

/// Write the layout overrides (validated, preserves other sections).
pub fn write_layout(niri_dir: &Path, l: &Layout) -> Result<(), String> {
    niri_cfg::apply_sections(niri_dir, &["layout"], &[layout_section(l)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::niri_cfg::Doc;

    const CONFIG: &str = include_str!("../../../dotfiles/niri/config.kdl");

    fn flat(src: &str) -> Vec<FlatNode> {
        let doc = Doc::parse(src).unwrap();
        doc.nodes.into_iter().map(|n| FlatNode { source: std::path::PathBuf::from("config.kdl"), node: n }).collect()
    }

    #[test]
    fn reads_the_real_config_effects() {
        let e = read_effects(&flat(CONFIG));
        assert!(e.blur_on);
        assert_eq!(e.passes, 3);
        assert_eq!(e.offset, 4.0);
        assert_eq!(e.noise, 0.03);
        assert_eq!(e.saturation, 1.2);
        assert_eq!(e.opacity_active, 0.95);
        assert_eq!(e.opacity_inactive, 0.90);
        assert_eq!(e.corner_radius, 20.0);
        assert!(e.exclusions.iter().any(|p| p == "^flow$"));
        assert!(e.exclusions.iter().any(|p| p.contains("ghostty")));
    }

    #[test]
    fn accepts_a_radius_for_every_window_and_rejects_one_for_some() {
        let all = "window-rule {\n    geometry-corner-radius 12\n}\n";
        let games = "window-rule {\n    match app-id=\"^gamescope$\"\n    geometry-corner-radius 0\n}\n";
        assert_eq!(read_effects(&flat(all)).corner_radius, 12.0);
        assert_eq!(read_effects(&flat(&format!("{all}{games}"))).corner_radius, 12.0);
    }

    #[test]
    fn reads_the_real_config_layout() {
        let l = read_layout(&flat(CONFIG));
        assert_eq!(l.gaps, 4.0);
        assert_eq!(l.presets.len(), 4);
        assert_eq!(l.presets[0], Width::Proportion(0.33333));
        assert_eq!(l.default, Some(Width::Proportion(0.5)));
    }

    #[test]
    fn later_override_wins() {
        let src = format!("{CONFIG}\nblur {{\n    passes 5\n}}\nwindow-rule {{\n    match is-active=true\n    opacity 0.8\n}}\n");
        let e = read_effects(&flat(&src));
        assert_eq!(e.passes, 5);
        assert_eq!(e.opacity_active, 0.8);
    }

    #[test]
    fn effects_sections_carry_exclusions_and_validate() {
        let e = Effects { exclusions: vec!["^flow$".into(), "^com\\.mitchellh\\.ghostty$".into()], ..Default::default() };
        let secs = effects_sections(&e);
        // blur + 2 opacity rules + radius rule.
        assert_eq!(secs.len(), 4);
        let active = &secs[1];
        assert!(active.children.iter().any(|c| c.name == "exclude" && c.prop("app-id").and_then(|v| v.as_str()) == Some("^flow$")));
        // Render and validate against real niri (read-only).
        let dir = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target")).join("test-tmp").join(format!("t6-eff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        write_effects(&dir, &e).expect("effects should validate");
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("blur {"));
        assert!(text.contains("opacity 0.95"));
        assert!(text.contains("exclude app-id=\"^flow$\""));
        assert!(text.contains("geometry-corner-radius"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn blur_off_renders_off() {
        let e = Effects { blur_on: false, ..Default::default() };
        let secs = effects_sections(&e);
        assert!(secs[0].child("off").is_some());
    }

    #[test]
    fn layout_section_round_trips_and_validates() {
        let l = Layout { gaps: 8.0, presets: vec![Width::Proportion(0.5), Width::Fixed(1280)], default: None };
        let sec = layout_section(&l);
        let back = read_layout(&[FlatNode { source: std::path::PathBuf::from("settings.kdl"), node: section_node(&sec) }]);
        assert_eq!(back.gaps, 8.0);
        assert_eq!(back.presets, vec![Width::Proportion(0.5), Width::Fixed(1280)]);
        assert_eq!(back.default, None);
        let dir = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target")).join("test-tmp").join(format!("t6-lay-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        write_layout(&dir, &l).expect("layout should validate");
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("gaps 8"));
        assert!(text.contains("fixed 1280"));
        assert!(!text.contains("focus-ring"), "Theme owns focus-ring");
        assert!(!text.contains("shadow"), "Theme owns shadow");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Render a Section back to a Node (via its KDL text) for read-back tests.
    fn section_node(s: &Section) -> niri_cfg::Node {
        let text = niri_cfg::render_section_text(s);
        Doc::parse(&text).unwrap().nodes.into_iter().next().unwrap()
    }

    #[test]
    fn effects_and_layout_preserve_each_other() {
        let dir = std::env::var_os("CARGO_TARGET_DIR").map(std::path::PathBuf::from).unwrap_or_else(|| std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target")).join("test-tmp").join(format!("t6-both-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("config.kdl"), "include optional=true \"settings.kdl\"\n").unwrap();
        write_effects(&dir, &Effects::default()).unwrap();
        write_layout(&dir, &Layout::default()).unwrap();
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("blur {"), "effects kept after layout write");
        assert!(text.contains("gaps"), "layout written");
        // And writing effects again keeps layout.
        write_effects(&dir, &Effects { passes: 5, ..Default::default() }).unwrap();
        let text = std::fs::read_to_string(dir.join("settings.kdl")).unwrap();
        assert!(text.contains("gaps"), "layout kept after effects write");
        assert!(text.contains("passes 5"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}