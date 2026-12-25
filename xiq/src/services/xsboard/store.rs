//! What is on the soundboard (`$XDG_STATE_HOME/xiq/xsboard/board.json`), its
//! sounds as a file each beside it: they are there however the user tidies up
//! where they came from.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// In percent.
pub const LOUDEST: u32 = 200;
/// Shorter than this, in seconds, nothing is heard.
pub const LEAST: f64 = 0.05;

/// What its key does while a sound is still heard.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Again {
    #[default]
    Over,
    Stop,
    Both,
}

impl Again {
    pub const ALL: [Again; 3] = [Again::Over, Again::Stop, Again::Both];

    pub fn name(self) -> &'static str {
        ["Starts over", "Stops it", "Adds one"][self as usize]
    }

    fn word(self) -> &'static str {
        ["over", "stop", "both"][self as usize]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pad {
    /// Its file goes by it.
    pub id: u32,
    pub name: String,
    /// As xic calls it.
    pub key: Option<String>,
    /// In percent.
    pub volume: u32,
    /// How long the file is, and what of it is heard, in seconds.
    pub length: f64,
    pub from: f64,
    pub to: f64,
    /// What makes it as loud as the others, in dB.
    pub level: f32,
    pub again: Again,
}

impl Pad {
    pub fn lasts(&self) -> f64 {
        self.to - self.from
    }

    /// How many times as loud as its file it is played.
    pub fn gain(&self) -> f32 {
        10f32.powf(self.level / 20.0) * self.volume as f32 / 100.0
    }

    /// It begins, or ends, at `t`.
    pub fn cut(&mut self, start: bool, t: f64) {
        match start {
            true => self.from = t.clamp(0.0, (self.to - LEAST).max(0.0)),
            false => self.to = t.clamp((self.from + LEAST).min(self.length), self.length),
        }
    }

    fn read(v: &Value) -> Option<Self> {
        let number = |name: &str| v[name].as_f64().filter(|n| n.is_finite());
        let length = number("length").filter(|l| *l > 0.0)?;
        let (from, to) = (number("from")?.clamp(0.0, length), number("to")?.clamp(0.0, length));
        Some(Pad {
            id: v["id"].as_u64()?.try_into().ok()?,
            name: v["name"].as_str()?.to_string(),
            key: v["key"].as_str().map(String::from),
            volume: (number("volume")? as u32).min(LOUDEST),
            length,
            from,
            to: if to > from { to } else { length },
            level: number("level")?.clamp(-60.0, 60.0) as f32,
            again: Again::ALL.into_iter().find(|a| v["again"] == a.word()).unwrap_or_default(),
        })
    }

    fn kept(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "key": self.key, "volume": self.volume, "length": self.length,
            "from": self.from, "to": self.to, "level": self.level, "again": self.again.word(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Board {
    /// The keys play them.
    pub on: bool,
    /// How loud those who hear the microphone hear them, and the user.
    pub others: u32,
    pub own: u32,
    /// The key that ends all that is heard.
    pub stop: Option<String>,
    pub pads: Vec<Pad>,
    /// Kept to be written again: a pad of a newer xiq, which this cannot read.
    odd: Vec<Value>,
}

impl Default for Board {
    fn default() -> Self {
        Board { on: true, others: 100, own: 60, stop: None, pads: Vec::new(), odd: Vec::new() }
    }
}

impl Board {
    fn parse(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        let usual = Board::default();
        let volume = |name: &str, usual: u32| v[name].as_u64().map_or(usual, |n| n.min(LOUDEST as u64) as u32);
        let mut board = Board { on: v["on"].as_bool().unwrap_or(true), others: volume("others", usual.others), own: volume("own", usual.own), stop: v["stop"].as_str().map(String::from), ..usual };
        for one in v["pads"].as_array()? {
            match Pad::read(one).filter(|p| board.pads.iter().all(|o| o.id != p.id)) {
                Some(pad) => board.pads.push(pad),
                None => board.odd.push(one.clone()),
            }
        }
        Some(board)
    }

    fn text(&self) -> String {
        let pads: Vec<Value> = self.pads.iter().map(Pad::kept).chain(self.odd.iter().cloned()).collect();
        json!({ "on": self.on, "others": self.others, "own": self.own, "stop": self.stop, "pads": pads }).to_string()
    }

    /// The one in `dir`, or an empty one; `None` for one that is there and
    /// cannot be read, over which nothing may be written.
    pub fn load(dir: &Path) -> Option<Self> {
        match std::fs::read_to_string(dir.join(FILE)) {
            Ok(text) => Self::parse(&text),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Self::default()),
            Err(_) => None,
        }
    }

    pub fn save(&self, dir: &Path) {
        let new = dir.join("board.json.tmp");
        let _ = std::fs::create_dir_all(dir);
        if std::fs::write(&new, self.text()).is_ok() {
            let _ = std::fs::rename(new, dir.join(FILE));
        }
    }

    /// A number after `last` that no sound has, nor a file in `dir`.
    pub fn free(&self, dir: &Path, last: u32) -> u32 {
        let odd = |id: u32| self.odd.iter().any(|v| v["id"] == id);
        (last + 1..).find(|&id| self.pads.iter().all(|p| p.id != id) && !odd(id) && !super::file(dir, id).exists()).unwrap_or(0)
    }

    pub fn pad(&self, id: u32) -> Option<&Pad> {
        self.pads.iter().find(|p| p.id == id)
    }

    pub fn pad_mut(&mut self, id: u32) -> Option<&mut Pad> {
        self.pads.iter_mut().find(|p| p.id == id)
    }

    /// The keys that are to be ours, as xic's `shell-keys` has them.
    pub fn keys(&self) -> String {
        let all: Vec<&str> = self.pads.iter().filter_map(|p| p.key.as_deref()).chain(self.stop.as_deref()).filter(|_| self.on).collect();
        if all.is_empty() { "none".into() } else { all.join(" ") }
    }
}

const FILE: &str = "board.json";

/// Where it is; nowhere in tests.
pub fn folder() -> Option<PathBuf> {
    crate::services::state::file("xsboard")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn pad(id: u32, name: &str, key: Option<&str>) -> Pad {
        Pad { id, name: name.into(), key: key.map(String::from), volume: 100, length: 4.0, from: 0.0, to: 4.0, level: 0.0, again: Again::Over }
    }

    fn board() -> Board {
        let cut = Pad { from: 0.5, to: 2.25, level: -7.5, volume: 130, again: Again::Stop, ..pad(3, "Wow", Some("Num1")) };
        Board { on: true, others: 90, own: 30, stop: Some("Num0".into()), pads: vec![cut, pad(1, "Horn", None)], odd: vec![] }
    }

    #[test]
    fn what_is_saved_comes_back() {
        assert_eq!(Board::parse(&board().text()), Some(board()));
        assert_eq!(Board::parse(&Board::default().text()), Some(Board::default()));
    }

    #[test]
    fn what_cannot_be_read_of_it_is_kept_and_a_damaged_one_is_not_written_over() {
        let newer = r#"{"pads":[{"id":7,"name":"Loop","shape":"?"},{"id":2,"name":"A","volume":999,"length":2,"from":1,"to":0.5,"level":0,"again":"?"}]}"#;
        let read = Board::parse(newer).unwrap();
        assert_eq!((read.pads.len(), read.pads[0].volume, read.pads[0].to), (1, LOUDEST, 2.0));
        assert!(read.text().contains("\"shape\":\"?\""));
        assert_eq!(read.free(Path::new("/nowhere"), 0), 1);
        assert_eq!(read.free(Path::new("/nowhere"), 900), 901);
        for text in ["", "{", "{\"pads\":3}"] {
            assert_eq!(Board::parse(text), None, "{text}");
        }
    }

    #[test]
    fn the_keys_are_xic_s_list_of_them() {
        assert_eq!(board().keys(), "Num1 Num0");
        assert_eq!(Board { on: false, ..board() }.keys(), "none");
        assert_eq!(Board::default().keys(), "none");
    }

    #[test]
    fn a_sound_is_cut_to_what_is_in_it() {
        let mut p = pad(1, "a", None);
        p.cut(true, 1.0);
        p.cut(false, 0.2);
        assert_eq!((p.from, p.to), (1.0, 1.0 + LEAST));
        p.cut(false, 9.0);
        p.cut(true, -1.0);
        assert_eq!((p.from, p.to), (0.0, 4.0));
        p.cut(true, 9.0);
        assert_eq!(p.from, 4.0 - LEAST);
        assert_eq!(Pad { level: 20.0, volume: 50, ..p }.gain(), 5.0);
    }
}
