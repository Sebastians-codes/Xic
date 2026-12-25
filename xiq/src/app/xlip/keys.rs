//! All that the keys do, on a page of its own: opened by `?` or the button
//! beside the gear, and gone with the next key, which still does what it does.

use super::view::Page;
use super::*;
use crate::ui::scene::HAlign;

/// What is pressed, one or more of them, and what that does.
type Row = (&'static [&'static str], &'static str);

/// Side by side, each of a few groups.
const COLUMNS: [&[(&str, &[Row])]; 3] = [
    &[
        ("Playing", &[
            (&["Space"], "Play, pause"),
            (&["\u{2190}", "\u{2192}"], "One picture back, on"),
            (&["Shift", "\u{2190}", "\u{2192}"], "One second"),
            (&["Home", "End"], "To the start, the end"),
            (&["F"], "Fill the screen"),
        ]),
        ("Timeline", &[
            (&["\u{2191}", "\u{2193}"], "To the next edge"),
            (&["Shift", "\u{2191}", "\u{2193}"], "To the next beat"),
            (&["+", "\u{2212}"], "Closer, further"),
            (&["Z"], "All of it, or close"),
            (&["PgUp", "PgDn"], "Along it"),
            (&["Wheel"], "Along it"),
            (&["Ctrl", "Wheel"], "Closer, further"),
        ]),
    ],
    &[
        ("Editing", &[
            (&["B"], "Split, or join again"),
            (&["I", "O"], "Start here, end here"),
            (&["Ctrl", "Click"], "Pick one part more"),
            (&["Shift", "Click"], "Pick all up to it"),
            (&["X"], "Cut out a part"),
            (&["Delete"], "Remove it"),
            (&["[", "]"], "Slower, faster"),
            (&["D"], "Repeat a part"),
            (&["<", ">"], "Move it earlier, later"),
            (&["J"], "Add clips"),
            (&["T"], "Write on the picture"),
            (&["P"], "Crop and shape"),
            (&["Ctrl", "Z"], "Undo"),
            (&["Ctrl", "Y"], "Redo"),
        ]),
        ("Sound", &[
            (&["A"], "Pick a track"),
            (&["\u{2191}", "\u{2193}"], "Another track"),
            (&["\u{2190}", "\u{2192}"], "Quieter, louder"),
            (&["M"], "Switch it off, on"),
        ]),
    ],
    &[
        ("Clips", &[
            (&["\u{2190}", "\u{2191}", "\u{2193}", "\u{2192}"], "Another clip"),
            (&["E"], "Edit it"),
            (&["R"], "Rename it"),
            (&["S"], "A favourite"),
            (&["Delete"], "Delete it"),
        ]),
        ("Copying", &[
            (&["Enter"], "Copy, ready to paste"),
            (&["0", "\u{2013}", "9"], "At most so many MB"),
            (&["K"], "Its sound to a key"),
        ]),
        ("Everywhere", &[
            (&["Tab"], "The next page"),
            (&["Esc"], "Back, or close"),
            (&["?"], "These keys"),
        ]),
    ],
];

/// How high a line is, at most, and what the keys of one have of its width.
const LINE: u32 = 30;
const CAPS: u32 = 118;

impl AppState {
    /// Shows them, or no longer.
    pub(super) fn show_keys(&mut self) {
        let Some(p) = self.xlip.panel.as_mut() else { return };
        p.keys = !p.keys;
        if p.keys {
            p.end_writing();
            self.pause();
        }
    }

    /// While they are shown, any key puts them away; true if that is all it
    /// does.
    pub(super) fn sheet_key(&mut self, key: &Key) -> bool {
        let asks = matches!(key, Key::Text(t) if t == "?");
        let Some(p) = self.xlip.panel.as_mut() else { return false };
        if p.keys && !asks {
            p.keys = false;
            return *key == Key::Escape;
        }
        if asks {
            self.show_keys();
        }
        asks
    }
}

/// All of them on `r`.
pub fn draw(page: &mut Page, r: Rect) {
    // A press anywhere puts them away.
    page.hit(r, r, Act::Keys);
    const GAP: u32 = 28;
    let w = (r.w - GAP * (COLUMNS.len() as u32 - 1)) / COLUMNS.len() as u32;
    // A group has a line for its name and some of one before the next.
    let lines = |column: &[(&str, &[Row])]| column.iter().map(|g| g.1.len() as u32 + 2).sum::<u32>();
    let most = COLUMNS.iter().map(|c| lines(c)).max().unwrap_or(1);
    let line = (r.h / most).min(LINE);
    for (n, column) in COLUMNS.iter().enumerate() {
        let (x, mut y) = (r.x + n as u32 * (w + GAP), r.y);
        for (name, rows) in *column {
            page.text(Rect::new(x, y, w, line), name, N::fg(), 15.0, HAlign::Left);
            y += line + 4;
            for (caps, what) in *rows {
                self::caps(page, Rect::new(x, y, CAPS, line), caps);
                page.text(Rect::new(x + CAPS + 8, y, w - CAPS - 8, line), what, N::fg(), 13.0, HAlign::Left);
                y += line;
            }
            y += line - 4;
        }
    }
}

/// The keys of one line, each as it looks on a keyboard.
fn caps(page: &mut Page, r: Rect, all: &[&str]) {
    let mut x = r.x;
    for cap in all {
        // (What is only between two is no key.)
        let is_key = *cap != "\u{2013}";
        let w = page.fonts.measure(Family::Sans, cap, 12.0, 0.0) + if is_key { 14 } else { 4 };
        let h = (r.h - 6).min(22);
        let at = Rect::new(x, r.y + (r.h - h) / 2, w.max(if is_key { h } else { 0 }), h);
        if is_key {
            page.panel(at, N::press_tint(), 6.0);
        }
        page.text(at, cap, if is_key { N::fg() } else { N::dim() }, 12.0, HAlign::Center);
        x = at.right() + 4;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{app, drawn, hit, mixing, texts, OF};
    use super::*;
    use crate::services::xlip::sound::Sound;

    /// What a cap says, as it is typed.
    fn key(cap: &str) -> Option<Key> {
        Some(match cap {
            "Space" => Key::Text(" ".into()),
            "\u{2190}" => Key::Left,
            "\u{2192}" => Key::Right,
            "\u{2191}" => Key::Up,
            "\u{2193}" => Key::Down,
            "Home" => Key::Home,
            "End" => Key::End,
            "PgUp" => Key::PageUp,
            "PgDn" => Key::PageDown,
            "Delete" => Key::Delete,
            "Enter" => Key::Enter,
            "Tab" => Key::Tab,
            "Esc" => Key::Escape,
            "\u{2212}" => Key::Text("-".into()),
            // (The mouse has no keys, and those are held.)
            "Wheel" | "Click" | "Shift" | "Ctrl" | "\u{2013}" => return None,
            other => Key::Text(other.to_lowercase()),
        })
    }

    /// In the middle of the second of three clips, or of its editor, with
    /// something of each kind there.
    fn at_work(group: &str) -> AppState {
        let mut app = if group == "Sound" { mixing(3).0 } else { app(3) };
        if matches!(group, "Clips" | "Copying" | "Everywhere") {
            // One below the other.
            app.xlip.panel.as_mut().unwrap().look = Clips::List;
            app.select_clip(1);
            return app;
        }
        app.xlip_act(Tab::Edit.act());
        let p = app.xlip.panel.as_mut().unwrap();
        let beats: Vec<f32> = (0..60).map(|k| k as f32 / 2.0).collect();
        p.heard.put("/a.mp3".into(), Sound { waves: Arc::new(vec![vec![0.5; 100]]), loud: [-9.0].into(), beats: beats.into() });
        p.change(|e, of| {
            e.split(10.0);
            e.split(20.0);
            e.add_song(Path::new("/a.mp3"), 30.0, 0.0, of);
        });
        p.deed += 1;
        p.change(|e, _| e.opens = 5);
        p.undo(true);
        p.at = 15.0;
        p.roll.put(Span(12.0, 18.0), OF.length);
        p.pick = match group {
            "Editing" => Pick::Part(10.0, 20.0),
            "Sound" => Pick::Track(1),
            _ => Pick::Nothing,
        };
        app
    }

    /// All that a key can change.
    fn state(app: &AppState) -> String {
        let p = app.xlip.panel.as_ref().unwrap();
        let edit = p.path().and_then(|path| p.works.edits.get(path));
        let of = p.source();
        format!("{:?}", (p.sel, p.at, p.tab, p.pick, p.keys, (&p.note, &p.ask, p.large, p.playing), (&p.naming, p.writing, p.adding.is_some(), &p.typed, app.xsboard.is_open()), of.map(|of| p.roll.to(of.length)), edit))
    }

    #[test]
    fn every_key_that_is_named_does_something_there() {
        for (group, rows) in COLUMNS.iter().flat_map(|c| c.iter()) {
            for (caps, what) in *rows {
                for cap in *caps {
                    // Where one can go back there has to be something before.
                    let mut app = at_work(group);
                    // (Nothing plays without a player: that has its own tests.)
                    let Some(key) = key(cap).filter(|_| *cap != "Space") else { continue };
                    let key = match (caps[0], *cap) {
                        ("Ctrl", "Z") => Key::Undo,
                        ("Ctrl", "Y") => Key::Redo,
                        ("Shift", up @ ("\u{2191}" | "\u{2193}")) => {
                            // (The keys held are the compositor's to tell.)
                            let was = state(&app);
                            assert!(app.go_to_beat(up == "\u{2193}") && state(&app) != was);
                            continue;
                        }
                        _ => key,
                    };
                    if key == Key::Escape {
                        app.xlip_act(Tab::Edit.act());
                    }
                    if *cap == "0" {
                        // A size begins with another digit.
                        app.xlip_key(Key::Text("1".into()));
                    }
                    let was = state(&app);
                    app.xlip_key(key);
                    let gone = app.xlip.panel.as_ref().is_none_or(|p| p.ext.target() == 0.0);
                    assert!(gone || state(&app) != was || app.xlip.making.is_some(), "{group}: {cap} is to be {what:?}");
                }
            }
        }
    }

    #[test]
    fn they_are_shown_by_a_key_or_the_button_and_the_next_one_puts_them_away() {
        let mut app = at_work("Editing");
        let shown = |app: &AppState| app.xlip.panel.as_ref().unwrap().keys;
        app.xlip_key(Key::Text("?".into()));
        // Nothing else but the pages can be pressed, on any screen.
        for sw in [900, 1280, 2560] {
            let hits = drawn(&app, sw);
            assert!(shown(&app) && hits.iter().all(|h| matches!(h.target, Target::Clip(Act::Keys | Act::Tab(_)))), "{hits:?}");
        }
        app.xlip_key(Key::Escape);
        assert!(!shown(&app) && app.xlip.panel.as_ref().unwrap().tab == Tab::Edit, "that was all Escape did");
        let button = hit(&app, Act::Keys);
        app.xlip_press(button, 0.0, 0.0);
        app.xlip_release();
        assert!(shown(&app));
        let was = app.xlip.panel.as_ref().unwrap().edit(&OF);
        app.xlip_key(Key::Text("d".into()));
        assert!(!shown(&app) && app.xlip.panel.as_ref().unwrap().edit(&OF) != was, "the key did what it does");
        for act in [Act::Keys, Tab::Edit.act()] {
            app.xlip_act(act);
        }
        assert!(!shown(&app), "a page is shown");
    }

    #[test]
    fn all_of_it_can_be_read_on_a_small_screen() {
        let mut app = at_work("Editing");
        app.xlip_act(Act::Keys);
        let said: Vec<String> = texts(&app, 900);
        for (name, rows) in COLUMNS.iter().flat_map(|c| c.iter()) {
            for text in rows.iter().map(|r| r.1).chain([*name]) {
                assert!(said.iter().any(|s| s == text), "{text:?} is cut short");
            }
        }
    }

    #[test]
    fn a_question_mark_can_be_written() {
        let mut app = at_work("Clips");
        app.xlip_act(Act::Rename);
        app.xlip_key(Key::Text("?".into()));
        let p = app.xlip.panel.as_ref().unwrap();
        assert!(p.naming.as_ref().unwrap().ends_with('?') && !p.keys);
    }
}
