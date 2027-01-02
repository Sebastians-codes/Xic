//! What comes of it as files, in a folder of its own.

use std::fs;

use super::*;
use crate::open;
use crate::save::Format;

struct Folder(PathBuf);

impl Folder {
    /// With a picture in it, as xic makes them.
    fn new(name: &str) -> Self {
        let at = std::env::temp_dir().join(format!("shots-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&at);
        fs::create_dir_all(&at).unwrap();
        let picture = Pixels { w: 800, h: 400, of: vec![GREY; 800 * 400] };
        fs::write(at.join("one.png"), picture.png().unwrap()).unwrap();
        Self(at)
    }

    fn rig(&self, name: &str) -> Rig {
        let path = self.0.join(name);
        let work = open::work(&path);
        Rig::with(130, 42, path, work)
    }

    fn names(&self) -> Vec<String> {
        let name = |entry: fs::DirEntry| entry.file_name().to_string_lossy().into_owned();
        let mut names: Vec<_> = fs::read_dir(&self.0).unwrap().flatten().map(name).collect();
        names.sort();
        names
    }

    fn picture(&self, name: &str) -> Pixels {
        let base = open::base(&self.0.join(name)).unwrap();
        base.whole().0.clone()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn filled(rig: &mut Rig) {
    rig.typed("bf");
    rig.drag((30, 7), (60, 17));
}

#[test]
fn a_picture_is_saved_beside_the_one_that_was_opened() {
    let folder = Folder::new("beside");
    let mut rig = folder.rig("one.png");
    filled(&mut rig);
    rig.ctrl('s');
    rig.jobs();
    assert!(rig.has("Saved as one edited.png"), "{}", rig.text());
    assert_eq!(folder.names(), ["one edited.png", "one.png"]);
    let red = word(COLORS[0], 255);
    assert_eq!(folder.picture("one.png").of[0], GREY);
    assert!(folder.picture("one edited.png").of.contains(&red));
    // the same file goes on with it, and nothing is lost now
    rig.ctrl('z');
    rig.ctrl('s');
    rig.jobs();
    assert!(!folder.picture("one edited.png").of.contains(&red));
    assert_eq!(folder.names().len(), 2);
    rig.ctrl('q');
    assert!(rig.app.is_closed);
}

#[test]
fn all_of_its_layers_are_there_another_day() {
    let folder = Folder::new("layers");
    let mut rig = folder.rig("one.png");
    filled(&mut rig);
    rig.ctrl('v');
    rig.jobs();
    rig.act(Act::Add(New::Filter(FILTERS[2].0)));
    let all = rig.app.history.now.clone();
    rig.press(KeyEvent { ctrl: true, shift: true, ..KeyEvent::of_char('s') });
    assert!(rig.app.tool == Tool::Save && rig.has("save the picture"), "{}", rig.text());
    rig.click_on("Save with its layers");
    rig.jobs();
    rig.jobs();
    assert!(rig.has("Saved as one.shots") && rig.app.tool == Tool::Filter, "{}", rig.text());
    assert_eq!(folder.names(), ["one.png", "one.shots"]);
    rig.ctrl('q');
    assert!(rig.app.is_closed);

    let mut rig = folder.rig("one.shots");
    let now = &rig.app.history.now;
    assert_eq!(now.layers.len(), all.layers.len());
    assert!(now.mark(1) == all.mark(1) && !rig.app.has_changes() && rig.has("one.shots"));
    assert!(!rig.app.history.can_go_back());
    // what is copied now is not what is kept in that file
    rig.drag((20, 20), (40, 24));
    rig.key(Key::Enter);
    rig.jobs();
    assert_eq!(rig.copied.try_iter().count(), 1);
    assert!(!rig.app.is_closed && rig.has("save its layers and close"), "{}", rig.text());
    rig.typed("s");
    rig.jobs();
    assert!(rig.app.is_closed);
    assert_eq!(folder.names(), ["one.png", "one.shots"], "over the same");

    // a picture of it is called as the first one was
    let mut rig = folder.rig("one.shots");
    assert_eq!(rig.layers().len(), all.layers.len() + 1);
    rig.act(Act::Export);
    rig.jobs();
    assert!(rig.has("Saved as one edited.png"), "{}", rig.text());
    let seen = scene::finished(rig.app.base.as_ref().unwrap(), &rig.app.history.now, None);
    let saved = folder.picture("one edited.png");
    assert_eq!((saved.w, saved.h), (seen.w, seen.h));
    // and it can lie on another as it is
    let flat = open::base(&folder.0.join("one.shots")).unwrap();
    assert_eq!(flat.whole().0.w, 800);
}

#[test]
fn what_is_closed_can_be_kept_with_its_layers() {
    let folder = Folder::new("asks");
    let mut rig = folder.rig("one.png");
    filled(&mut rig);
    rig.ctrl('q');
    assert!(rig.has("with its layers"), "{}", rig.text());
    rig.typed("l");
    assert!(!rig.app.is_closed);
    rig.jobs();
    assert!(rig.app.is_closed);
    assert_eq!(folder.names(), ["one.png", "one.shots"]);
}

#[test]
fn it_is_saved_where_one_wants_it_and_over_nothing() {
    let folder = Folder::new("where");
    fs::write(folder.0.join("mine.png"), "mine").unwrap();
    fs::create_dir(folder.0.join("in")).unwrap();
    let mut rig = folder.rig("one.png");
    filled(&mut rig);
    let mut to = |path: &str| {
        rig.ui.sender().post(Msg::Where(path.into()));
        rig.settle();
        rig.jobs();
        rig.text()
    };
    assert!(to("mine.png").contains("there is something of that name already"));
    assert!(to("gone/mine.png").contains("there is no such folder"));
    assert!(to("in/two.png").contains("Saved as two.png"));
    assert!(to("in/two").contains("Saved as two.png"), "over its own");
    assert!(to("in/all.shots").contains("Saved as all.shots"));
    assert_eq!(fs::read(folder.0.join("mine.png")).unwrap(), b"mine");
    assert_eq!(folder.names(), ["in", "mine.png", "one.png"]);
    assert!(open::work(&folder.0.join("in/all.shots")).is_ok());
    assert_eq!(rig.app.title(), "all.shots");
    // where there is no ffmpeg there is only this to see
    rig.ui.sender().post(Msg::Where("in/two.webp".into()));
    rig.settle();
    rig.jobs();
    assert_eq!(rig.app.format(), Format::Webp);
    if rig.has("Saved as two.webp") {
        assert!(fs::read(folder.0.join("in/two.webp")).unwrap().starts_with(b"RIFF"));
    }
}

#[test]
fn the_page_says_how_large_the_file_gets() {
    let folder = Folder::new("page");
    let mut rig = folder.rig("one.png");
    rig.typed("S");
    assert!(rig.has("weighing…") && rig.has("The file that was opened"), "{}", rig.text());
    rig.jobs();
    assert!(rig.has("kB as a PNG"), "{}", rig.text());
    assert!(rig.app.is_idle(Dial::Quality), "nothing is lost in a PNG");
    rig.click_on("JPEG");
    assert!(rig.app.format() == Format::Jpeg && !rig.app.is_idle(Dial::Quality));
    rig.app.slide(Dial::Quality, 40);
    rig.settle();
    assert_eq!(rig.app.export.quality, 40);
    rig.jobs();
    rig.key(Key::Escape);
    assert!(rig.app.tool == Tool::Arrow && !rig.app.is_closed);
}
