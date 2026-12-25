//! What was done to a clip, and a project of several, as a file each, so that
//! it is there after the shell was started anew: JSON under
//! `$XDG_STATE_HOME/xiq/xlip`. What cannot be read whole is not read at all,
//! and stays where it is.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::SystemTime;

use serde_json::{json, Value};

use super::edit::{Cut, Edit, Pace, Quality, Source, RATES, RECORDED, SPEEDS};
use super::frame::{Frame, Zoom, CLOSEST, SHAPES};
use super::join::WAYS;
use super::shots::{Shot, MOST};
use super::song::{self, Song};
use super::title::{self, Text, COLOURS, LOOKS};
use super::voice::{Part, Voice};

/// The parts of the folder: of clips by themselves, and of projects, whose
/// files are called what the project is.
pub const CLIPS: &str = "clips";
pub const PROJECTS: &str = "projects";

/// What is read back is this near to what was written.
const NEAR: f64 = 1e-6;

/// Where they are; none in tests.
pub fn folder() -> Option<PathBuf> {
    crate::services::state::file("xlip")
}

/// What is done, and to what: the first of the clips, if they are several.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub clip: PathBuf,
    pub own: Source,
    pub edit: Edit,
}

impl Note {
    /// `None` for what no JSON can say, as a file's name that is no text.
    pub fn text(&self) -> Option<String> {
        let mut files: Vec<(&Path, &Source)> = vec![(&self.clip, &self.own)];
        let mut shots = Vec::new();
        for shot in &self.edit.shots {
            let there = files.iter().position(|f| *f == (shot.path.as_path(), &*shot.of));
            let k = there.unwrap_or(files.len());
            if there.is_none() {
                files.push((&shot.path, &shot.of));
            }
            shots.push(json!({ "file": k, "from": shot.from, "to": shot.to, "lanes": shot.lanes, "loud": shot.loud.as_deref() }));
        }
        let files: Option<Vec<Value>> = files.into_iter().map(|(path, of)| Some(json!({ "path": path.to_str()?, "is": source(of) }))).collect();
        let e = &self.edit;
        let songs: Option<Vec<Value>> = e.songs.iter().map(song).collect();
        let v = json!({
            "form": 1,
            "files": files?,
            "shots": shots,
            "start": e.start,
            "end": e.end,
            "cuts": e.cuts.iter().map(|c| json!({ "from": c.from, "to": c.to, "way": WAYS.iter().position(|w| w.0 == c.way), "takes": c.takes })).collect::<Vec<_>>(),
            "opens": e.opens,
            "closes": e.closes,
            "speed": e.speed,
            "paces": e.paces.iter().map(|p| json!({ "from": p.from, "to": p.to, "speed": p.speed })).collect::<Vec<_>>(),
            "frame": { "shape": e.frame.shape, "whole": e.frame.whole, "x": e.frame.x, "y": e.frame.y, "by": e.frame.by },
            "zooms": e.zooms.iter().map(|z| json!({ "from": z.from, "to": z.to, "x": z.x, "y": z.y, "by": z.by, "ease": z.ease })).collect::<Vec<_>>(),
            "texts": e.texts.iter().map(text).collect::<Vec<_>>(),
            "height": e.height,
            "rate": e.rate,
            "megabits": if let Quality::Megabits(m) = e.quality { Some(m) } else { None },
            "megabytes": if let Quality::Megabytes(m) = e.quality { Some(m) } else { None },
            "voices": e.voices.iter().map(voice).collect::<Vec<_>>(),
            "even": e.even,
            "songs": songs?,
        });
        Some(v.to_string())
    }

    pub fn parse(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        if v["form"] != 1 {
            return None;
        }
        let files: Vec<(PathBuf, Arc<Source>)> = all(&v["files"], |f| Some((f["path"].as_str()?.into(), Arc::new(to_source(&f["is"])?))))?;
        let (clip, own) = files.first()?.clone();
        let shots = all(&v["shots"], |s| {
            let (path, of) = files.get(count(s, "file")? as usize)?.clone();
            let loud = if s["loud"].is_null() { None } else { Some(all(&s["loud"], |l| Some(l.as_f64()? as f32))?.into()) };
            Some(Shot { path, of, from: number(s, "from")?, to: number(s, "to")?, lanes: all(&s["lanes"], |l| usize::try_from(l.as_u64()?).ok())?, loud })
        })?;
        let f = &v["frame"];
        let edit = Edit {
            shots,
            start: number(&v, "start")?,
            end: number(&v, "end")?,
            cuts: all(&v["cuts"], |c| Some(Cut { from: number(c, "from")?, to: number(c, "to")?, way: WAYS.get(count(c, "way")? as usize)?.0, takes: count(c, "takes")? }))?,
            opens: count(&v, "opens")?,
            closes: count(&v, "closes")?,
            speed: number(&v, "speed")?,
            paces: all(&v["paces"], |p| Some(Pace { from: number(p, "from")?, to: number(p, "to")?, speed: number(p, "speed")? }))?,
            frame: Frame { shape: small(f, "shape")?, whole: f["whole"].as_bool()?, x: number(f, "x")?, y: number(f, "y")?, by: number(f, "by")? },
            zooms: all(&v["zooms"], |z| Some(Zoom { from: number(z, "from")?, to: number(z, "to")?, x: number(z, "x")?, y: number(z, "y")?, by: number(z, "by")?, ease: count(z, "ease")? }))?,
            texts: all(&v["texts"], to_text)?,
            height: perhaps(&v, "height")?,
            rate: count(&v, "rate")?,
            quality: match (perhaps(&v, "megabits")?, perhaps(&v, "megabytes")?) {
                (None, None) => Quality::Best,
                (Some(m), None) => Quality::Megabits(m),
                (None, Some(m)) => Quality::Megabytes(m),
                _ => return None,
            },
            voices: all(&v["voices"], to_voice)?,
            even: v["even"].as_bool()?,
            songs: all(&v["songs"], to_song)?,
        };
        let note = Note { clip, own: Arc::unwrap_or_clone(own), edit };
        note.holds().then_some(note)
    }

    /// Whether xlip can go on from it: all in it is where it can be. Files
    /// can be damaged, or changed by hand.
    fn holds(&self) -> bool {
        let e = &self.edit;
        // (All are pictures with sound, or all are sound alone.)
        let has = |of: &Source| of.length > 0.0 && (of.w > 0) == (of.h > 0) && of.is_sound() == self.own.is_sound();
        let shot = |s: &Shot| has(&s.of) && 0.0 <= s.from && s.from < s.to && s.to <= s.of.length + NEAR && s.lanes.len() == s.of.tracks.len() && s.lanes.iter().all(|l| *l < 1000);
        if !has(&self.own) || e.shots.len() > MOST || !e.shots.iter().all(shot) {
            return false;
        }
        let whole = e.together(&self.own);
        let within = |from: f64, to: f64| 0.0 <= from && from <= to && to <= whole.length + NEAR;
        let share = |x: f64| (0.0..=1.0).contains(&x);
        let ordered = |all: &[(f64, f64)]| all.iter().all(|s| within(s.0, s.1)) && all.windows(2).all(|w| w[0].1 <= w[1].0 + NEAR);
        let spans = |all: &[Part]| all.iter().map(|p| (p.from, p.to)).collect::<Vec<_>>();
        within(e.start, e.end)
            && e.start < e.end
            && ordered(&e.cuts.iter().map(|c| (c.from, c.to)).collect::<Vec<_>>())
            && ordered(&e.paces.iter().map(|p| (p.from, p.to)).collect::<Vec<_>>())
            && ordered(&e.zooms.iter().map(|z| (z.from, z.to)).collect::<Vec<_>>())
            && e.voices.iter().all(|v| ordered(&spans(&v.parts)))
            && e.voices.len() == whole.tracks.len()
            && SPEEDS.contains(&e.speed)
            && e.paces.iter().all(|p| SPEEDS.contains(&p.speed))
            && (e.frame.shape as usize) < SHAPES.len()
            && [(e.frame.x, e.frame.y, e.frame.by)].into_iter().chain(e.zooms.iter().map(|z| (z.x, z.y, z.by))).all(|(x, y, by)| share(x) && share(y) && (1.0..=CLOSEST).contains(&by))
            && e.texts.iter().all(|t| within(t.from, t.to) && share(t.x) && share(t.y) && (t.look as usize) < LOOKS.len() && (t.colour as usize) < COLOURS.len() && title::SIZES.contains(&t.size))
            && RATES.contains(&e.rate)
            && e.songs.len() <= song::MOST
            && e.songs.iter().all(|s| (s.beats as usize) < song::BEATS.len() && s.length > 0.0 && s.skip >= 0.0 && 0.0 <= s.from && s.from < s.to)
    }
}

fn source(of: &Source) -> Value {
    json!({ "length": of.length, "w": of.w, "h": of.h, "tracks": of.tracks, "all": of.all, "mixed": of.mixed, "plain": of.plain, "rate": of.rate, "bytes": of.bytes })
}

fn to_source(v: &Value) -> Option<Source> {
    let tracks = all(&v["tracks"], |t| t.as_str().map(String::from))?;
    Some(Source { length: number(v, "length")?, w: count(v, "w")?, h: count(v, "h")?, tracks, all: v["all"].as_bool()?, mixed: v["mixed"].as_bool().unwrap_or(false), plain: v["plain"].as_bool()?, rate: count(v, "rate").filter(|r| RECORDED.contains(r)).unwrap_or(RECORDED[0]), bytes: v["bytes"].as_u64()? })
}

fn text(t: &Text) -> Value {
    json!({ "from": t.from, "to": t.to, "text": t.text, "x": t.x, "y": t.y, "size": t.size, "look": t.look, "colour": t.colour, "fade": t.fade })
}

fn to_text(v: &Value) -> Option<Text> {
    Some(Text { from: number(v, "from")?, to: number(v, "to")?, text: v["text"].as_str()?.into(), x: number(v, "x")?, y: number(v, "y")?, size: count(v, "size")?, look: small(v, "look")?, colour: small(v, "colour")?, fade: count(v, "fade")? })
}

fn voice(v: &Voice) -> Value {
    let parts: Vec<Value> = v.parts.iter().map(|p| json!({ "from": p.from, "to": p.to, "percent": p.percent, "fade": p.fade })).collect();
    json!({ "on": v.on, "volume": v.volume, "parts": parts })
}

fn to_voice(v: &Value) -> Option<Voice> {
    let parts = all(&v["parts"], |p| Some(Part { from: number(p, "from")?, to: number(p, "to")?, percent: count(p, "percent")?, fade: count(p, "fade")? }))?;
    Some(Voice { on: v["on"].as_bool()?, volume: count(v, "volume")?, parts })
}

fn song(s: &Song) -> Option<Value> {
    Some(json!({ "path": s.path.to_str()?, "length": s.length, "from": s.from, "to": s.to, "skip": s.skip, "volume": s.volume, "fade": s.fade, "beats": s.beats }))
}

fn to_song(v: &Value) -> Option<Song> {
    Some(Song { path: v["path"].as_str()?.into(), length: number(v, "length")?, from: number(v, "from")?, to: number(v, "to")?, skip: number(v, "skip")?, volume: count(v, "volume")?, fade: count(v, "fade")?, beats: small(v, "beats")? })
}

/// All of a list, or nothing if one of it cannot be read.
fn all<T>(v: &Value, one: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    v.as_array()?.iter().map(one).collect()
}

fn number(v: &Value, name: &str) -> Option<f64> {
    v[name].as_f64().filter(|n| n.is_finite())
}

/// None of xlip's is larger; a sum of some is still a number.
fn count(v: &Value, name: &str) -> Option<u32> {
    v[name].as_u64().filter(|n| *n <= 1_000_000).map(|n| n as u32)
}

fn small(v: &Value, name: &str) -> Option<u8> {
    v[name].as_u64().and_then(|n| u8::try_from(n).ok())
}

/// A number that may not be there.
fn perhaps(v: &Value, name: &str) -> Option<Option<u32>> {
    if v[name].is_null() { Some(None) } else { count(v, name).map(Some) }
}

/// One as it was found.
pub struct Found {
    pub file: PathBuf,
    pub written: SystemTime,
    /// `None` if it cannot be read.
    pub note: Option<Note>,
}

/// All that lie in `dir`.
pub fn read(dir: &Path) -> Vec<Found> {
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path());
    let notes = files.filter(|p| p.extension().is_some_and(|x| x == "json"));
    notes
        .map(|file| {
            let note = std::fs::read_to_string(&file).ok().and_then(|t| Note::parse(&t));
            let written = std::fs::metadata(&file).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH);
            Found { file, written, note }
        })
        .collect()
}

/// Puts them on the disk, on a thread of its own: a write can wait for the
/// disk for most of a second. All that was given to it is there once it is
/// gone.
#[derive(Default)]
pub struct Writer {
    /// What a file is to hold; `None`: it goes.
    files: Option<Sender<(PathBuf, Option<String>)>>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    pub fn put(&mut self, path: PathBuf, text: Option<String>) {
        if self.files.is_none() {
            // Nothing is written by two at a time.
            self.end();
            let (files, given) = channel();
            self.thread = std::thread::Builder::new().name("xiq-xlip-notes".into()).spawn(move || write(&given)).ok();
            self.files = Some(files);
        }
        if let Some(files) = &self.files {
            let _ = files.send((path, text));
        }
    }

    /// The thread ends as soon as it has nothing left to write.
    pub fn rest(&mut self) {
        self.files = None;
    }

    fn end(&mut self) {
        self.rest();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.end();
    }
}

fn write(given: &Receiver<(PathBuf, Option<String>)>) {
    while let Ok(first) = given.recv() {
        // Of what changed again meanwhile only how it is now.
        let last: BTreeMap<_, _> = std::iter::once(first).chain(given.try_iter()).collect();
        // One that has another name is there twice, never not at all.
        let (gone, new): (Vec<_>, Vec<_>) = last.into_iter().partition(|f| f.1.is_none());
        for (path, text) in new {
            if let Err(e) = put(&path, &text.unwrap_or_default()) {
                eprintln!("xiq: xlip could not keep {}: {e}", path.display());
            }
        }
        for (path, _) in gone {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The file is what it was or what it is to be, whatever happens meanwhile.
fn put(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let new = path.with_extension("new");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_data()?;
    std::fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::xlip::join::Way;

    fn own() -> Source {
        Source { length: 29.983333, w: 2560, h: 1600, tracks: vec!["Overwatch".into(), "Discord".into()], all: false, mixed: false, plain: true, rate: 120, bytes: 225_000_000 }
    }

    /// One with something of everything.
    fn full() -> Note {
        let (own, clip) = (own(), PathBuf::from("/c/Overwatch 2026-12-24 09-05-00.mp4"));
        let other = Source { length: 12.1, tracks: vec!["Portal".into()], ..own.clone() };
        let mut edit = Edit::none(&own);
        edit.set_start(1.0 / 3.0);
        edit.append((&clip, &own), Path::new("/c/Å \"b\".mp4"), &other);
        let of = edit.together(&own);
        edit.cut(20.1, 21.7);
        edit.split(9.123456789);
        (edit.cuts[0].way, edit.cuts[0].takes) = (Way::Wipe, 10);
        edit.pace(12.0, 14.0, 0.25);
        (edit.opens, edit.closes) = (5, 10);
        edit.frame = Frame { shape: 2, whole: true, x: 0.123, y: 1.0, by: 1.75 };
        edit.zooms.push(Zoom { from: 2.0, to: 6.0, x: 0.1, ..Zoom::default() });
        edit.texts.push(Text { from: 1.0, to: 5.0, text: "Wait \u{2014} \"what\"?\nå".into(), look: 3, colour: 6, ..Text::default() });
        edit.add_song(Path::new("/m/Night Drive.mp3"), 200.7, 3.0, &of);
        edit.voices[1].put(Part { from: 3.0, to: 6.5, percent: 25, fade: 5 });
        (edit.voices[1].on, edit.voices[1].volume) = (true, 140);
        (edit.height, edit.rate, edit.quality) = (Some(1080), 30, Quality::Megabytes(20));
        Note { clip, own, edit }
    }

    #[test]
    fn what_was_done_to_clips_comes_back_to_the_last_digit() {
        let note = full();
        assert!(note.holds());
        assert_eq!(Note::parse(&note.text().unwrap()), Some(note));
        let mut plain = Note { edit: Edit::none(&own()), ..full() };
        for quality in [Quality::Best, Quality::Megabits(12)] {
            plain.edit.quality = quality;
            assert_eq!(Note::parse(&plain.text().unwrap()), Some(plain.clone()));
        }
        // As it was recorded is still known as that.
        plain.edit.quality = Quality::Best;
        assert!(Note::parse(&plain.text().unwrap()).unwrap().edit.is_none(&own()));
    }

    #[test]
    fn rejects_one_that_is_cut_short_or_has_something_where_it_cannot_be() {
        let text = full().text().unwrap();
        for at in (0..text.len()).filter(|&at| text.is_char_boundary(at)) {
            assert!(Note::parse(&text[..at]).is_none(), "{at}");
        }
        let v: Value = serde_json::from_str(&text).unwrap();
        let bad = [
            ("/form", json!(2)),
            ("/end", json!(1e9)),
            ("/start", json!(42.5)),
            ("/speed", json!(0.0)),
            ("/rate", json!(0)),
            ("/frame/shape", json!(9)),
            ("/frame/by", json!(0.0)),
            ("/shots/1/file", json!(7)),
            ("/shots/1/lanes", json!([])),
            ("/shots/0/to", json!(300.0)),
            ("/files/0/is/w", json!(0)),
            ("/files/1/is/length", json!(-1.0)),
            ("/cuts/0/way", json!(5)),
            ("/cuts/1/from", json!(2.0)),
            ("/zooms/0/x", json!(1.5)),
            ("/texts/0/look", json!(4)),
            ("/texts/0/size", json!(1000)),
            ("/voices", json!([])),
            ("/voices/1/parts/0/to", json!(1.0)),
            ("/songs/0/from", json!(-1.0)),
            ("/megabits", json!(4)),
        ];
        for (place, wrong) in bad {
            let mut v = v.clone();
            *v.pointer_mut(place).unwrap() = wrong;
            assert!(Note::parse(&v.to_string()).is_none(), "{place}");
            // Nor with it not there.
            let (of, name) = place.rsplit_once('/').unwrap();
            if let (Some(of), false) = (v.pointer_mut(of).and_then(|o| o.as_object_mut()), name == "megabits") {
                of.remove(name);
                assert!(Note::parse(&v.to_string()).is_none(), "no {place}");
            }
        }
    }

    #[test]
    fn files_hold_what_was_said_last_and_a_damaged_one_is_found_but_not_read() {
        let dir = std::env::temp_dir().join(format!("xiq-xlip-notes-{}", std::process::id()));
        let mut writer = Writer::default();
        let (a, b, c) = (dir.join("a.json"), dir.join("b.json"), dir.join("c.json"));
        let mut note = full();
        for end in [8.0, 9.0, 10.0] {
            note.edit.set_end(end, &own());
            writer.put(a.clone(), note.text());
        }
        writer.put(b.clone(), note.text());
        writer.rest();
        writer.put(b.clone(), None);
        writer.put(c.clone(), Some("{\"form\":1".into()));
        drop(writer);
        let mut found = read(&dir);
        found.sort_by(|p, q| p.file.cmp(&q.file));
        assert_eq!(found.iter().map(|f| (&f.file, f.note.as_ref())).collect::<Vec<_>>(), [(&a, Some(&note)), (&c, None)]);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing half written lies there");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(read(&dir).is_empty());
    }
}
