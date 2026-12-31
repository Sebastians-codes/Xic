use std::cell::RefCell;
use std::fs;
use std::process::Command;
use std::rc::Rc;
use std::thread;
use std::time::Instant;

use qxtui::anim::Clock;
use qxtui::core::{Id, Ui};
use qxtui::render::width;

use super::*;
use crate::preview::bar::Does;
use crate::preview::stage::Coming;
use crate::testing::Keeper;
use qxtui::core::keymap::{Keymap, parse_keys};

mod book;
mod left;
mod paper;

/// Takes the sound and lets nobody hear it.
const DEAF: &[Player] = &[Player { program: "sh", arguments: &["-c", "exec cat > /dev/null"] }];

#[derive(Default)]
struct Shell {
    said: Vec<PreviewEvent>,
}

impl App for Shell {
    type Msg = PreviewEvent;

    fn update(&mut self, _ui: &mut Ui<Self>, said: PreviewEvent) {
        self.said.push(said);
    }
}

struct Rig {
    ui: Ui<Shell>,
    shell: Shell,
    preview: Id<Preview>,
    folder: PathBuf,
    /// The terminal, where there is one that keeps pictures.
    keeper: Option<Keeper>,
}

impl Rig {
    /// A preview whose jobs run when [`Rig::settle`] says, on a clock that [`Rig::pass`] moves.
    fn new(name: &str) -> Self {
        let mut rig = Self::live(name);
        rig.ui.set_clock(Clock::Virtual(Duration::ZERO));
        rig.ui.hold_jobs();
        rig
    }

    /// One in real time.
    fn live(name: &str) -> Self {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders");
        let folder = tests.join(name);
        _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        let thumbs = Thumbs::new(&folder.join("cache"));
        Self::over(folder, thumbs)
    }

    /// One in real time over a folder that is there.
    fn over(folder: PathBuf, thumbs: Thumbs) -> Self {
        let types: Types = Arc::new(|path| {
            let end = path.extension().and_then(|end| end.to_str()).unwrap_or_default();
            let types = [
                ("md", "text/markdown"),
                ("png", "image/png"),
                ("jpg", "image/jpeg"),
                ("svg", "image/svg+xml"),
                ("wav", "audio/x-wav"),
                ("pdf", "application/pdf"),
                ("gif", "image/gif"),
                ("html", "text/html"),
                ("epub", "application/epub+zip"),
            ];
            let known = types.iter().find(|(known, _)| *known == end);
            known.map_or("text/plain", |(_, mime)| mime).to_owned()
        });
        let mut ui = Ui::new(60, 14);
        let mut widget = Preview::new(types, thumbs);
        widget.players = DEAF;
        let preview = ui.root(widget);
        ui.on(preview, Some);
        ui.focus(preview);
        let mut rig = Self { ui, shell: Shell::default(), preview, folder, keeper: None };
        rig.frame();
        rig
    }

    fn file(&self, name: &str, content: &str) -> PathBuf {
        let path = self.folder.join(name);
        fs::write(&path, content).unwrap();
        path
    }

    fn ffmpeg(&self, name: &str, arguments: &[&str]) -> PathBuf {
        let path = self.folder.join(name);
        let mut command = Command::new("ffmpeg");
        command.args(["-nostdin", "-v", "error", "-y", "-f", "lavfi", "-i"]).args(arguments);
        assert!(command.arg(&path).status().unwrap().success());
        path
    }

    fn with<T>(
        &mut self,
        call: impl FnOnce(&mut Preview, &mut Cx<'_, Shell, PreviewEvent>) -> T,
    ) -> T {
        self.ui.with(&mut self.shell, self.preview, call).unwrap()
    }

    fn show(&mut self, path: &Path) {
        self.with(|preview, cx| preview.show(cx, path));
    }

    fn widget(&self) -> &Preview {
        self.ui.get(self.preview).unwrap()
    }

    fn frame(&mut self) {
        if self.keeper.is_none() {
            self.ui.frame(&mut self.shell, &mut Vec::new());
            return;
        }
        self.turn();
        // pictures are unpacked and sent by threads
        let begun = Instant::now();
        while Arc::strong_count(&self.widget().coming) > 1 {
            assert!(begun.elapsed() < Duration::from_secs(20), "a picture never came");
            thread::sleep(Duration::from_millis(1));
            self.turn();
        }
        self.turn();
    }

    fn turn(&mut self) {
        self.ui.turn(&mut self.shell);
        self.ui.drain();
        if let Some(keeper) = &mut self.keeper {
            keeper.hear();
        }
    }

    /// Runs the jobs, and those that they lead to.
    fn settle(&mut self) {
        for _ in 0..6 {
            self.ui.run_held_jobs();
            self.frame();
        }
    }

    fn pass(&mut self, time: Duration) {
        self.ui.clock_mut().advance(time);
        self.frame();
    }

    fn press(&mut self, key: KeyEvent) -> bool {
        let used = self.ui.send_key(&mut self.shell, self.preview, &key);
        self.frame();
        used
    }

    fn write(&mut self, words: &str) {
        for ch in words.chars() {
            self.press(KeyEvent::of_char(ch));
        }
    }

    fn row(&self, y: i32) -> String {
        self.ui.screen().row_text(y).trim().to_owned()
    }

    /// The rows of the bar under what plays.
    fn bar(&self) -> String {
        let Content::Media(stage) = &self.widget().content else { return String::new() };
        let bar = stage.placed().bar;
        (bar.y..bar.bottom()).map(|y| self.row(y)).collect()
    }

    /// The cells of a piece of it.
    fn cells(&self, does: Does) -> Rect {
        let Content::Media(stage) = &self.widget().content else { panic!("a bar") };
        let placed = stage.placed();
        placed.plan.cells(does, placed.bar).unwrap()
    }

    /// A row without the bar beside it.
    fn words(&self, y: i32) -> String {
        self.row(y).chars().take(50).collect::<String>().trim_end().to_owned()
    }

    fn all(&self) -> String {
        (0..self.ui.size().h).map(|y| self.row(y) + "\n").collect()
    }

    /// What was said of files on the screen.
    fn shown(&self) -> Vec<&str> {
        let facts = self.shell.said.iter().filter_map(|said| match said {
            PreviewEvent::Shown(facts) => facts.path.file_name(),
            _ => None,
        });
        facts.map(|name| name.to_str().unwrap()).collect()
    }

    fn wait_for(&mut self, what: &str, is_so: impl Fn(&Self) -> bool) {
        let begun = Instant::now();
        while !is_so(self) {
            assert!(begun.elapsed() < Duration::from_secs(20), "{what}:\n{}", self.all());
            thread::sleep(Duration::from_millis(5));
            self.frame();
        }
    }

    fn click(&mut self, x: i32, y: i32) {
        self.mouse(MouseKind::Press, x, y);
        self.mouse(MouseKind::Release, x, y);
    }

    fn mouse(&mut self, kind: MouseKind, x: i32, y: i32) {
        self.send(&Self::event(kind, x, y));
    }

    fn event(kind: MouseKind, x: i32, y: i32) -> MouseEvent {
        let (px, py) = (-1, -1);
        let (shift, ctrl, alt) = (false, false, false);
        MouseEvent { x, y, button: 0, kind, px, py, shift, ctrl, alt }
    }

    fn send(&mut self, event: &MouseEvent) {
        self.ui.dispatch_mouse(&mut self.shell, event);
        self.frame();
    }

    /// The cell where words begin that are on the screen.
    fn find(&self, words: &str) -> Option<(i32, i32)> {
        (0..self.ui.size().h).find_map(|y| {
            let row = self.ui.screen().row_text(y);
            Some((width::of_text(&row[..row.find(words)?]), y))
        })
    }

    /// A letter with Ctrl, the way it takes from the terminal.
    fn ctrl(&mut self, ch: char) {
        let key = KeyEvent { ctrl: true, ..KeyEvent::of_char(ch) };
        self.ui.dispatch_key(&mut self.shell, &key);
        self.frame();
    }

    /// What Ctrl+C copies.
    fn copied(&mut self) -> Option<String> {
        let copied = Rc::new(RefCell::new(None));
        let into = copied.clone();
        self.ui.set_clipboard(move |text| *into.borrow_mut() = Some(text.to_owned()), || None);
        self.ctrl('c');
        copied.take()
    }

    /// The letters on the ground of selected text.
    fn filled(&self) -> String {
        let (screen, size) = (self.ui.screen(), self.ui.size());
        let cells = (0..size.h).flat_map(|y| (0..size.w).map(move |x| (x, y)));
        let cells = cells.filter_map(|(x, y)| screen.get(x, y));
        cells.filter(|cell| cell.bg == self.ui.theme().accent).map(|cell| cell.ch()).collect()
    }
}

#[test]
fn of_files_walked_past_only_the_last_is_shown() {
    let mut rig = Rig::new("view-walk");
    let files = ["one", "two", "three"].map(|name| rig.file(name, &format!("this is {name}")));
    rig.show(&files[0]);
    rig.settle();
    assert!(rig.row(0).starts_with("≡  one") && rig.all().contains("this is one"));
    rig.show(&files[1]);
    rig.frame();
    // the old one stays until the new one is there
    assert!(rig.row(0).starts_with("≡  one") && rig.all().contains("this is one"));
    rig.show(&files[2]);
    rig.settle();
    assert!(rig.row(0).starts_with("≡  three") && rig.all().contains("this is three"));
    assert_eq!(rig.shown(), ["one", "three"]);
    // its answer is on the way already
    rig.show(&files[0]);
    rig.ui.run_held_jobs();
    rig.show(&files[1]);
    rig.frame();
    assert!(rig.row(0).starts_with("≡  three"));
    rig.settle();
    assert_eq!(rig.shown(), ["one", "three", "two"]);
}

#[test]
fn a_file_that_cannot_be_read_says_why_and_the_next_one_is_shown() {
    let mut rig = Rig::new("view-missing");
    let here = rig.file("here", "I am here");
    rig.show(&rig.folder.join("gone"));
    rig.settle();
    assert!(rig.row(0).starts_with("gone"));
    assert!(rig.all().contains("No such file"), "{}", rig.all());
    rig.show(&here);
    rig.settle();
    assert!(rig.all().contains("I am here"));
}

#[test]
fn a_broken_picture_says_so() {
    let mut rig = Rig::new("view-broken");
    let good = rig.ffmpeg("good.png", &["color=red:s=32x20", "-frames:v", "1"]);
    let begun = fs::read(good).unwrap()[..20].to_vec();
    let broken: [(&str, Vec<u8>); 3] = [
        ("cut.png", begun),
        ("junk.jpg", [&b"\xff\xd8\xff"[..], &[0xff; 5000]].concat()),
        ("open.svg", b"<svg xmlns='http://www.w3.org/2000/svg'><rect".to_vec()),
    ];
    for (name, bytes) in broken {
        let path = rig.folder.join(name);
        fs::write(&path, bytes).unwrap();
        rig.show(&path);
        rig.pass(SETTLE);
        rig.settle();
        assert!(
            rig.row(0).starts_with(&format!("▨  {name}")) && rig.all().contains("ffmpeg"),
            "{}",
            rig.all()
        );
    }
}

#[test]
fn what_is_selected_outlives_the_rest_of_a_text_in_another_encoding() {
    let mut rig = Rig::new("view-encoding");
    let mut bytes = "éabcdef\n".repeat(20).into_bytes();
    bytes.extend("plain words here\n".repeat(80_000).into_bytes());
    bytes.extend([0xfc; 4000]);
    let path = rig.folder.join("mixed.txt");
    fs::write(&path, bytes).unwrap();
    rig.show(&path);
    rig.ui.run_held_jobs();
    rig.frame();
    rig.mouse(MouseKind::Press, 9, 2);
    rig.mouse(MouseKind::Motion, 10, 3);
    rig.mouse(MouseKind::Release, 10, 3);
    let selected = |rig: &Rig| match &rig.widget().content {
        Content::Code(code) => code.selected_text().map(Cow::into_owned),
        _ => None,
    };
    assert!(selected(&rig).is_some_and(|text| text.contains('é')));
    rig.settle();
    assert!(rig.widget().facts().unwrap().content.contains(&"Windows-1252".to_owned()));
    assert_eq!(selected(&rig), None);
}

#[test]
fn a_file_written_again_is_shown_anew_where_one_was() {
    let mut rig = Rig::new("view-again");
    let lines = |to: usize| (1..=to).map(|line| format!("line {line}\n")).collect::<String>();
    let again = |rig: &mut Rig| rig.with(|preview, cx| preview.look_again(cx));
    let log = rig.file("log", &lines(100));
    rig.show(&log);
    rig.settle();
    for _ in 0..40 {
        rig.write("j");
    }
    rig.pass(Duration::from_secs(1));
    let top = rig.words(2);
    assert!(top.ends_with("line 41"), "{top}");
    rig.file("log", &lines(300));
    again(&mut rig);
    // written once more before it was read
    rig.ui.run_held_jobs();
    rig.file("log", &lines(500));
    let turn = rig.widget().turn;
    again(&mut rig);
    again(&mut rig);
    assert_eq!(rig.widget().turn, turn, "a look under way is not begun anew");
    rig.settle();
    assert_eq!(rig.widget().facts().unwrap().content, ["500 lines"]);
    assert_eq!(rig.words(2), top);
    // shorter than where one was
    rig.file("log", &lines(20));
    again(&mut rig);
    rig.settle();
    rig.pass(Duration::from_secs(1));
    assert!(rig.words(13).ends_with("line 20"), "{}", rig.all());

    let prose = rig.file("prose.md", &lines(100).replace('\n', "\n\n"));
    rig.show(&prose);
    rig.settle();
    for _ in 0..40 {
        rig.write("j");
    }
    rig.pass(Duration::from_secs(1));
    let top = rig.words(2);
    assert_eq!(top, "line 21");
    rig.file("prose.md", &lines(900).replace('\n', "\n\n"));
    again(&mut rig);
    rig.settle();
    assert_eq!(rig.words(2), top);
    assert_eq!(rig.widget().facts().unwrap().content, ["1800 lines"]);

    rig.show(&log);
    rig.settle();
    fs::remove_file(&log).unwrap();
    again(&mut rig);
    rig.settle();
    assert!(rig.all().contains("No such file"), "{}", rig.all());
}

#[test]
fn a_long_text_written_again_keeps_its_place_until_all_of_it_is_read() {
    let mut rig = Rig::new("view-again-long");
    let text = "some words that make a line\n".repeat(100_000);
    let log = rig.file("log", &text);
    rig.show(&log);
    rig.settle();
    rig.write("G");
    rig.pass(Duration::from_secs(1));
    let bottom = rig.words(13);
    assert!(bottom.starts_with("100000"), "{bottom}");
    rig.file("log", &(text + "the end\n"));
    rig.with(|preview, cx| preview.look_again(cx));
    rig.ui.run_held_jobs();
    rig.frame();
    assert_eq!(rig.words(13), bottom);
    rig.settle();
    assert_eq!(rig.words(13), bottom);
    assert_eq!(rig.widget().facts().unwrap().content, ["100001 lines"]);
}

/// What is painted: the file before while the next one is on its way.
fn seen(rig: &Rig) -> &Content {
    let preview = rig.widget();
    preview.left.as_ref().map_or(&preview.content, |left| &left.content)
}

#[test]
fn a_picture_written_again_stays_until_the_new_one_is_ready() {
    let mut rig = Rig::new("view-again-picture");
    let picture = rig.ffmpeg("a.png", &["color=red:s=320x200", "-frames:v", "1"]);
    let standing = |rig: &Rig| match seen(rig) {
        Content::Media(stage) => {
            (stage.picture.as_ref().map(|picture| picture.id()), stage.look.unwrap().width)
        }
        _ => (None, 0.0),
    };
    rig.show(&picture);
    rig.settle();
    let (old, wide) = standing(&rig);
    assert!(old.is_some() && wide == 320.0);
    rig.ffmpeg("a.png", &["color=blue:s=100x200", "-frames:v", "1"]);
    rig.with(|preview, cx| preview.look_again(cx));
    rig.ui.run_held_jobs();
    rig.frame();
    assert_eq!(standing(&rig), (old, 320.0));
    rig.settle();
    let (new, wide) = standing(&rig);
    assert!(new.is_some() && new != old && wide == 100.0);
}

#[test]
fn a_picture_that_takes_long_does_not_hold_the_one_before_for_ever() {
    let mut rig = Rig::new("view-slow-picture");
    let [one, two] = ["one.png", "two.png"]
        .map(|name| rig.ffmpeg(name, &["color=red:s=320x200", "-frames:v", "1"]));
    rig.show(&one);
    rig.settle();
    rig.pass(SETTLE);
    rig.show(&two);
    // it is known what it is, and nobody decodes it
    rig.ui.run_held_jobs();
    rig.frame();
    rig.pass(STAYS - Duration::from_millis(1));
    assert!(rig.row(0).starts_with("▨  one.png"));
    assert_eq!(rig.widget().facts().map(|facts| &facts.path), Some(&one));
    assert!(!rig.shown().contains(&"two.png"));
    rig.pass(Duration::from_millis(1));
    assert!(rig.row(0).starts_with("▨  two.png"));
    assert_eq!(rig.shown().last(), Some(&"two.png"));
    rig.settle();
    assert!(matches!(seen(&rig), Content::Media(stage) if stage.picture.is_some()));
}

#[test]
fn a_video_keeps_its_own_size_when_its_thumbnail_comes() {
    let mut rig = Rig::with_pictures("view-small-video");
    let clip = rig.ffmpeg("a.gif", &["testsrc=s=300x200:d=0.2"]);
    let thumbs = Thumbs::new(&rig.folder.join("cache"));
    thumbs.get(&clip, "image/gif", Edge::Large, &Cancel::default()).unwrap();
    rig.with(|preview, cx| preview.ahead(cx, std::slice::from_ref(&clip)));
    rig.settle();
    rig.pass(SETTLE);
    rig.settle();
    rig.show(&clip);
    // the thumbnail is there, the first frame not yet
    rig.frame();
    let Content::Media(stage) = &rig.widget().content else { panic!("no stage") };
    assert!(stage.picture.is_some() && stage.fit.is_none(), "not the thumbnail");
    let picture = stage.placed().picture;
    assert_eq!((picture.w, picture.h, stage.is_small), (30, 10, false));
    assert!(stage.small.is_some(), "nothing to show beside the bar's round ends");
}

#[test]
fn a_late_old_picture_leaves_the_one_that_is_coming() {
    let mut rig = Rig::new("view-late-picture");
    let photo = rig.ffmpeg("a.png", &["color=red:s=320x200", "-frames:v", "1"]);
    rig.show(&photo);
    rig.settle();
    rig.with(|preview, cx| {
        let [old, new] = [(); 2].map(|()| cx.ui.video(Size::new(8, 8), Pixels::Rgba).0);
        let id = new.id();
        let Content::Media(stage) = &mut preview.content else { panic!("no stage") };
        let fit = stage.fit.unwrap();
        stage.coming = Some(Coming { id, picture: None, fit, loupe: None });
        // asked for another size twice, a video on its way stays on it
        stage.stay();
        assert!(stage.coming.is_some(), "the video was given up");
        preview.moved(cx, old);
        let Content::Media(stage) = &preview.content else { panic!("no stage") };
        assert!(stage.coming.is_some(), "the old one took it away");
        preview.moved(cx, new);
        let Content::Media(stage) = &preview.content else { panic!("no stage") };
        assert_eq!(stage.picture.as_ref().map(|picture| picture.id()), Some(id));
    });
}

#[test]
fn what_is_next_is_there_at_once() {
    let mut rig = Rig::new("view-ahead");
    let files = ["one", "two", "three"].map(|name| rig.file(name, &format!("this is {name}")));
    let gone = rig.folder.join("gone");
    rig.show(&files[0]);
    let next = [gone, files[1].clone(), files[2].clone()];
    rig.with(|preview, cx| preview.ahead(cx, &next));
    rig.settle();
    // not while one may still be walking on
    assert!(rig.widget().near.is_empty());
    rig.pass(SETTLE);
    assert_eq!(rig.widget().prepared, Some(next[0].clone()));
    // given up for something to be done now, it is taken up again
    rig.with(|preview, cx| preview.look(cx));
    assert_eq!(rig.widget().prepared, None);
    rig.settle();
    assert_eq!(rig.widget().near.len(), 2);
    rig.show(&files[2]);
    rig.frame();
    assert!(rig.all().contains("this is three"));
    // and what was written since is seen
    rig.file("two", "this is new");
    rig.show(&files[1]);
    rig.settle();
    assert!(rig.all().contains("this is new"));
}

#[test]
fn the_arrows_step_and_a_window_can_have_them_scroll() {
    let mut rig = Rig::new("view-keys");
    let lines: String = (1..=100).map(|line| format!("line {line}\n")).collect();
    let long = rig.file("long", &lines);
    rig.show(&long);
    rig.settle();
    rig.shell.said.clear();
    for key in [Key::Down, Key::Up, Key::Space] {
        assert!(rig.press(KeyEvent::of(key)));
    }
    let said = [PreviewEvent::Step(1), PreviewEvent::Step(-1), PreviewEvent::Close];
    assert_eq!(rig.shell.said, said);
    rig.ui.get_mut(rig.preview).unwrap().steps = false;
    rig.shell.said.clear();
    assert!(!rig.all().contains("line 14\n"));
    for _ in 0..5 {
        rig.press(KeyEvent::of(Key::Down));
    }
    rig.pass(Duration::from_secs(1));
    assert!(rig.shell.said.is_empty() && !rig.all().contains(" line 1\n"), "{}", rig.all());
}

#[test]
fn words_are_found_in_a_text_and_the_field_goes_with_the_file() {
    let mut rig = Rig::new("view-find");
    let code = rig.file("code", "a bee\na bean\na bed\nnothing\n");
    let prose = rig.file("prose.md", "# A bee\n\nTo be or not to be.\n");
    rig.show(&code);
    rig.settle();
    rig.write("/be");
    assert!(rig.row(13).ends_with('…'), "{}", rig.row(13));
    rig.settle();
    assert_eq!(rig.row(13).split_once("  ").unwrap().1.trim(), "1 of 3");
    rig.press(KeyEvent::of(Key::Enter));
    assert!(rig.row(13).ends_with("2 of 3"));
    // typing on stays where one is
    rig.write("a");
    rig.settle();
    assert!(rig.row(13).starts_with("/ bea") && rig.row(13).ends_with("1 of 1"));
    rig.write("x");
    rig.settle();
    assert!(rig.row(13).ends_with("not found"));
    rig.press(KeyEvent::of(Key::Escape));
    assert_eq!(rig.row(13), "");
    assert!(!rig.shell.said.contains(&PreviewEvent::Close));

    rig.write("/be");
    rig.show(&prose);
    rig.settle();
    assert_eq!(rig.row(13), "");
    rig.write("/be");
    assert!(rig.row(13).ends_with("1 of 3"), "{}", rig.row(13));
}

#[test]
fn two_clicks_select_a_word_wherever_the_file_has_it() {
    let mut rig = Rig::new("view-word");
    let code = rig.file("code", "a bee\na bean\na bed\nnothing\n");
    rig.show(&code);
    rig.settle();
    let y = (0..14).find(|&y| rig.row(y).ends_with("a bean")).unwrap();
    let x = rig.ui.screen().row_text(y).find("bean").unwrap() as i32 + 1;
    let selected = |rig: &Rig| match &rig.widget().content {
        Content::Code(code) => code.selected_text().map(Cow::into_owned),
        _ => panic!("a text"),
    };
    rig.click(x, y);
    assert_eq!(selected(&rig), None);
    rig.click(x, y);
    assert_eq!(selected(&rig).as_deref(), Some("bean"));
    // two on different lines are not a pair
    rig.click(x, y);
    rig.click(x, y + 1);
    assert_eq!(selected(&rig), None);
}

#[test]
fn a_drag_selects_text_of_every_kind_and_it_can_be_seen() {
    let mut rig = Rig::new("view-drag");
    let words = "One two three.";
    let text = rig.file("notes.txt", words);
    let code = rig.file("code.rs", &format!("// {words}\n"));
    let prose = rig.file("notes.md", "# Head\n\n- One [two](https://a.org) three.\n");
    let page = rig.file("page.html", &format!("<h1>Head</h1><ul><li>{words}</ul>"));
    let paper = rig.file("paper.pdf", &crate::testing::pdf(&[&[words]], &[], ""));
    let book = book::put(
        &rig,
        "book.epub",
        &book::book(&[("Head", book::chapter("Head", &format!("<p>{words}</p>")))], &[]),
    );
    for (path, viewer) in [&text, &code, &prose, &page, &paper, &book]
        .into_iter()
        .flat_map(|path| [(path, false), (path, true)])
    {
        rig.with(|preview, _| preview.viewer = viewer);
        rig.show(path);
        rig.pass(SETTLE);
        rig.settle();
        let name = format!("{path:?}, large: {viewer}:\n{}", rig.all());
        let (x, y) = rig.find("two").expect(&name);
        rig.mouse(MouseKind::Press, x, y);
        rig.mouse(MouseKind::Motion, x + 6, y);
        assert_eq!(rig.filled(), "two th", "{name}");
        rig.mouse(MouseKind::Release, x + 6, y);
        assert_eq!(rig.copied().as_deref(), Some("two th"), "{name}");
        // the same with a click and a shifted one, and backwards
        rig.click(x + 6, y);
        assert_eq!((rig.filled(), rig.copied()), (String::new(), None), "{name}");
        let shift = |kind| MouseEvent { shift: true, ..Rig::event(kind, x - 4, y) };
        rig.send(&shift(MouseKind::Press));
        rig.send(&shift(MouseKind::Release));
        assert_eq!(rig.copied().as_deref(), Some("One two th"), "{name}");
        // Escape lets go of it, and closes nothing
        rig.press(KeyEvent::of(Key::Escape));
        assert_eq!((rig.filled(), rig.copied()), (String::new(), None), "{name}");
        assert!(!rig.shell.said.contains(&PreviewEvent::Close), "{name}");
        rig.pass(Duration::from_secs(2));
        rig.click(x + 1, y);
        rig.click(x + 1, y);
        assert_eq!(rig.copied().as_deref(), Some("two"), "{name}");
        rig.ctrl('a');
        assert!(rig.copied().is_some_and(|all| all.contains(words)), "{name}");
        rig.press(KeyEvent::of(Key::Escape));
        rig.pass(Duration::from_secs(2));
    }
}

#[test]
fn a_picture_waits_until_nobody_walks_on() {
    let mut rig = Rig::new("view-picture");
    let [one, two] = ["one.png", "two.png"]
        .map(|name| rig.ffmpeg(name, &["color=red:s=320x200", "-frames:v", "1"]));
    let fit = |rig: &Rig| match &rig.widget().content {
        Content::Media(stage) => stage.fit,
        _ => None,
    };
    rig.show(&one);
    rig.settle();
    let first = fit(&rig).expect("decoded at once");
    assert!(rig.row(0).ends_with("320 × 200"));
    rig.show(&two);
    rig.settle();
    // meanwhile the one before stays, with its name
    assert!(rig.row(0).starts_with("▨  one.png") && fit(&rig).is_none());
    rig.pass(SETTLE);
    rig.settle();
    assert!(rig.row(0).starts_with("▨  two.png") && fit(&rig) == Some(first));
    // another room, another picture, once it has kept its size
    rig.ui.resize(30, 14);
    rig.frame();
    rig.settle();
    assert!(fit(&rig) == Some(first));
    rig.pass(REFIT);
    rig.settle();
    assert!(fit(&rig).is_some_and(|fit| fit.cells.w < first.cells.w));
}

#[test]
fn a_sound_is_steered_with_keys_and_pointer_and_ends_with_its_file() {
    let mut rig = Rig::live("view-sound");
    let sound = rig.ffmpeg("sound.wav", &["anullsrc=r=48000:cl=stereo", "-t", "60"]);
    let text = rig.file("text", "words");
    let standing = |rig: &Rig| rig.widget().run().map(Run::standing);
    let at = |rig: &Rig| standing(rig).map_or(0.0, |now| now.at);
    rig.show(&sound);
    rig.wait_for("it plays", |rig| at(rig) > 0.1);
    assert!(rig.all().contains("48 kHz · 16 bit · stereo"), "{}", rig.all());
    let bar = rig.bar();
    assert!(bar.contains("▐▐") && bar.contains("1:00"), "{bar}");

    rig.write("p");
    assert!(standing(&rig).unwrap().paused && rig.bar().contains('▶'), "{}", rig.bar());
    assert!(rig.widget().clock.is_none());
    rig.press(KeyEvent { shift: true, ..KeyEvent::of(Key::Right) });
    assert!((10.0..11.0).contains(&at(&rig)), "{}", at(&rig));
    rig.write("m");
    assert!(rig.bar().contains('×') && !rig.widget().volume().1, "{}", rig.bar());
    rig.write("-");
    assert_eq!(rig.widget().volume(), (95, true));

    // dragged along the line it goes on only once it is let go
    rig.write("p");
    let line = rig.cells(Does::Line);
    rig.mouse(MouseKind::Press, line.x, line.y);
    assert!(at(&rig) < 2.0 && standing(&rig).unwrap().paused);
    rig.mouse(MouseKind::Motion, line.x + line.w / 2, line.y);
    // to the cell, of the few there are
    assert!((at(&rig) - 30.0).abs() < 60.0 / f64::from(line.w), "{}", at(&rig));
    rig.mouse(MouseKind::Release, line.x + line.w / 2, line.y);
    assert!(!standing(&rig).unwrap().paused);

    let Content::Media(stage) = &rig.widget().content else { panic!("a sound") };
    let run = Arc::clone(&stage.run.as_ref().unwrap().1);
    rig.show(&text);
    rig.wait_for("the text", |rig| rig.all().contains("words"));
    // its threads let go of it
    rig.wait_for("the end", |_| Arc::strong_count(&run) == 1);
    assert_eq!(rig.widget().volume(), (95, true));
}

#[test]
fn what_does_not_begin_by_itself_begins_when_asked() {
    let mut rig = Rig::live("view-asked");
    let sound = rig.ffmpeg("sound.wav", &["anullsrc=r=48000:cl=stereo", "-t", "60"]);
    rig.ui.get_mut(rig.preview).unwrap().plays = false;
    rig.show(&sound);
    rig.wait_for("the bar", |rig| rig.bar().contains("1:00"));
    assert!(rig.widget().run().is_none_or(|run| run.standing().paused));
    assert!(rig.bar().contains('▶'), "{}", rig.bar());
    rig.press(KeyEvent::of(Key::Enter));
    rig.wait_for("it plays", |rig| rig.widget().run().is_some_and(|run| run.standing().at > 0.1));
}

#[test]
fn what_a_sign_is_for_is_told_once_the_pointer_rests_on_it() {
    let mut rig = Rig::live("view-told");
    let sound = rig.ffmpeg("sound.wav", &["anullsrc=r=48000:cl=stereo", "-t", "60"]);
    rig.ui.set_clock(Clock::Virtual(Duration::ZERO));
    let preview = rig.ui.get_mut(rig.preview).unwrap();
    (preview.plays, preview.viewer) = (false, true);
    rig.show(&sound);
    rig.wait_for("the bar", |rig| rig.bar().contains("1:00"));
    let point = |rig: &mut Rig, does| {
        let cells = rig.cells(does);
        rig.mouse(MouseKind::Motion, cells.x, cells.y);
    };
    point(&mut rig, Does::Whole);
    rig.pass(Duration::from_millis(300));
    assert!(!rig.all().contains("Fill"), "{}", rig.all());
    rig.pass(Duration::from_millis(300));
    assert!(rig.all().contains("Fill the window  F"), "{}", rig.all());
    // from one to the next there is nothing to wait for
    point(&mut rig, Does::Toggle);
    assert!(rig.all().contains("Play  P") && !rig.all().contains("Fill"), "{}", rig.all());
    rig.mouse(MouseKind::Motion, 0, 0);
    rig.pass(Duration::from_secs(1));
    assert!(!rig.all().contains("Play  P"), "{}", rig.all());
}

#[test]
fn what_nobody_can_hear_says_why() {
    const NONE: &[Player] = &[Player { program: "no-such-player", arguments: &[] }];
    let mut rig = Rig::live("view-unheard");
    let sound = rig.ffmpeg("sound.wav", &["anullsrc=r=48000:cl=stereo", "-t", "60"]);
    rig.ui.get_mut(rig.preview).unwrap().players = NONE;
    rig.show(&sound);
    let says = |rig: &Rig| rig.widget().says(Does::Sound).unwrap_or_default();
    rig.wait_for("the reason", |rig| says(rig).starts_with("No sound: "));
    assert!(says(&rig).contains("no-such-player"), "{}", says(&rig));
}

#[test]
fn a_key_the_user_chose_stands_for_the_one_it_took_the_place_of() {
    let mut rig = Rig::new("view-own-key");
    let mut keys = Keymap::default();
    let find = keys.add("view_find", "Find", IN_VIEW, "/").unwrap();
    keys.bind(find, parse_keys("z").unwrap());
    rig.ui.get_mut(rig.preview).unwrap().keys = Some(Arc::new(keys));
    let path = rig.file("words.txt", "one\ntwo\n");
    rig.show(&path);
    rig.settle();
    assert!(!rig.press(KeyEvent::of_char('/')), "the key taken away still works");
    assert!(rig.widget().find.is_none());
    rig.press(KeyEvent::of_char('z'));
    assert!(rig.widget().find.is_some());
    // what is typed into the search is not a command
    rig.write("z/");
    assert!(rig.all().contains("z/"), "{}", rig.all());
}
