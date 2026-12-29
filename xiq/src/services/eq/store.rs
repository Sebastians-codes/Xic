//! The equalizer's curves in a file: the user's own, and what each output
//! plays. One that cannot be read is put aside, not written over.

use std::io;
use std::path::Path;

use serde_json::{json, Value};

use super::{Band, Bands, Choice, Curve, Kept, BANDS, FLAT, LETTERS, MOST, OWN};

pub fn load(path: &Path) -> Kept {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Kept::default(),
        Err(e) => {
            eprintln!("xiq: {}: {e}", path.display());
            return Kept::default();
        }
    };
    read(&text).unwrap_or_else(|| {
        let aside = path.with_extension("json.broken");
        eprintln!("xiq: {} cannot be read: it is now {}", path.display(), aside.display());
        let _ = std::fs::rename(path, aside);
        Kept::default()
    })
}

pub fn save(path: &Path, kept: &Kept) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // All of it or nothing, whenever it ends.
    let new = path.with_extension("json.new");
    std::fs::write(&new, written(kept))?;
    std::fs::rename(new, path)
}

fn written(kept: &Kept) -> String {
    let curve = |c: &Curve| {
        let bands: Vec<_> = c.bands.iter().map(|b| json!({ "hz": b.hz, "db": b.db, "q": b.q })).collect();
        json!({ "id": c.id, "name": c.name, "bands": bands })
    };
    let curves: Vec<_> = kept.own.iter().map(curve).collect();
    let outputs: serde_json::Map<_, _> = kept.outputs.iter().map(|(name, c)| (name.clone(), json!({ "on": c.on, "curve": c.curve }))).collect();
    format!("{:#}\n", json!({ "curves": curves, "outputs": outputs }))
}

/// `None` if it is no file of ours. What is wrong in one of ours is left out,
/// or as it is to begin with.
fn read(text: &str) -> Option<Kept> {
    let all: Value = serde_json::from_str(text).ok()?;
    let (curves, outputs) = (all.get("curves")?.as_array()?, all.get("outputs")?.as_object()?);
    let mut kept = Kept::default();
    for curve in curves.iter().filter_map(curve) {
        if kept.own.len() < MOST && kept.own.iter().all(|c| c.id != curve.id) {
            kept.own.push(curve);
        }
    }
    let choice = |v: &Value| Some(Choice { on: v.get("on")?.as_bool()?, curve: number(v.get("curve")?)? });
    kept.outputs = outputs.iter().filter_map(|(name, v)| Some((name.clone(), choice(v)?))).collect();
    Some(kept)
}

fn number(v: &Value) -> Option<u32> {
    v.as_u64()?.try_into().ok()
}

fn curve(v: &Value) -> Option<Curve> {
    let id = number(v.get("id")?).filter(|id| (OWN..u32::MAX).contains(id))?;
    let name: String = v.get("name")?.as_str()?.chars().take(LETTERS).collect();
    let bands = v.get("bands")?.as_array()?;
    let mut all: Bands = FLAT;
    for (band, v) in all.iter_mut().zip(bands).take(BANDS) {
        let of = |key: &str, other: f32| v.get(key).and_then(Value::as_f64).map_or(other, |n| n as f32);
        *band = Band { hz: of("hz", band.hz), db: of("db", 0.0), q: of("q", band.q) }.within();
    }
    Some(Curve { id, name, bands: all })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept() -> Kept {
        let mut bands = FLAT;
        bands[2] = Band { hz: 333.3, db: -4.25, q: 2.5 };
        let own = vec![Curve { id: 101, name: "Größe \"8\"".into(), bands }, Curve { id: 100, name: "b".into(), bands: FLAT }];
        let outputs = [("alsa_output.usb".to_string(), Choice { on: true, curve: 101 }), ("hdmi".into(), Choice { on: false, curve: 3 })].into();
        Kept { own, outputs }
    }

    #[test]
    fn what_is_saved_comes_back_as_it_was() {
        assert_eq!(read(&written(&kept())), Some(kept()));
        assert_eq!(read(&written(&Kept::default())), Some(Kept::default()));
    }

    #[test]
    fn a_file_that_cannot_be_read_is_put_aside_and_none_is_no_trouble() {
        let dir = std::env::temp_dir().join(format!("xiq-eq-{}", std::process::id()));
        let path = dir.join("deep/eq.json");
        assert_eq!(load(&path), Kept::default());
        assert!(!dir.exists(), "nothing is written by looking");
        save(&path, &kept()).unwrap();
        assert_eq!(load(&path), kept());
        std::fs::write(&path, "{ half").unwrap();
        assert_eq!(load(&path), Kept::default());
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(dir.join("deep/eq.json.broken")).unwrap(), "{ half");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn what_is_wrong_in_a_file_is_left_out_or_brought_within_bounds() {
        let text = r#"{ "curves": [
            { "id": 100, "name": "ok", "bands": [ { "hz": 5, "db": 90, "q": "x" }, { "db": -3 } ] },
            { "id": 100, "name": "the same number", "bands": [] },
            { "id": 7, "name": "a number of ours", "bands": [] },
            { "name": "none", "bands": [] }, 5 ],
            "outputs": { "a": { "on": true, "curve": 100 }, "b": { "on": 1, "curve": 100 }, "c": 3 } }"#;
        let kept = read(text).unwrap();
        assert_eq!(kept.own.len(), 1);
        let bands = kept.own[0].bands;
        assert_eq!(bands[0], Band { hz: 20.0, db: 12.0, q: FLAT[0].q });
        assert_eq!(bands[1], Band { db: -3.0, ..FLAT[1] });
        assert_eq!(bands[2..], FLAT[2..]);
        assert_eq!(kept.outputs.keys().collect::<Vec<_>>(), ["a"]);
        for nothing in ["", "[]", "{}", r#"{ "curves": 1, "outputs": {} }"#] {
            assert_eq!(read(nothing), None, "{nothing}");
        }
    }
}
