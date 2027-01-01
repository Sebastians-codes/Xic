//! Films the window frame by frame while folders and files are gone through, and counts what
//! blinks: a cell that goes empty, or back to what it was, before it is what it stays.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use qxtui::Size;
use qxtui::anim::Clock;
use qxtui::render::cell::Cell;
use qxtui::terminal::{HeadlessHandle, HeadlessTerminal};

use super::*;
use crate::testing::{Keeper, number, pictured};

const SCREEN: Size = Size::new(150, 40);
/// The time from one frame to the next, less than a frame takes: pictures are made in real time,
/// and on a slow machine too they are to be there before a limit has passed.
const BEAT: Duration = Duration::from_millis(1);
/// The frames without a change after which nothing more comes.
const REST: usize = 80;

struct Film {
    ui: Ui<Files>,
    app: Files,
    terminal: HeadlessHandle,
    home: PathBuf,
    /// Where the terminal keeps pictures.
    keeper: Option<Keeper>,
    /// Cells and signs of folders seen so far whose picture it didn't have, each frame's counted.
    missing: usize,
    /// The pictures folders had for signs.
    signs: HashSet<u32>,
}

/// The cells that blinked in one piece of film.
#[derive(Debug, Default, PartialEq, Eq)]
struct Blinks {
    /// Empty for a while, with something before and after.
    emptied: usize,
    /// Back to what they were, with something else between.
    back: usize,
    /// Changed more than once in whatever way.
    twice: usize,
}

const NONE: Blinks = Blinks { emptied: 0, back: 0, twice: 0 };

fn blinks(frames: &[Vec<Cell>]) -> Blinks {
    let mut all = Blinks::default();
    for at in 0..frames[0].len() {
        let mut looks: Vec<&Cell> = frames.iter().map(|frame| &frame[at]).collect();
        looks.dedup();
        let filled = |cells: &[&Cell]| cells.iter().any(|cell| !cell.is_blank());
        let mut places = 0..looks.len();
        all.emptied += usize::from(
            places
                .clone()
                .any(|n| looks[n].is_blank() && filled(&looks[..n]) && filled(&looks[n + 1..])),
        );
        all.back += usize::from(places.any(|n| looks[n + 1..].contains(&looks[n])));
        all.twice += usize::from(looks.len() > 2);
    }
    all
}

impl Film {
    /// A home with a folder of photos, one of folders with photos in them, and an empty one, in a
    /// terminal that shows pictures as blocks of colour, or keeps them.
    fn new(test: &str, keeps: bool) -> Self {
        let at = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-folders").join(test);
        _ = std::fs::remove_dir_all(&at);
        let home = at.join("home");
        for folder in ["a photos", "b trips/one", "b trips/two", "c empty"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        // a folder shows only what is known to be a picture
        std::fs::create_dir_all(at.join("data/mime")).unwrap();
        std::fs::write(at.join("data/mime/globs2"), "50:image/png:*.png\n").unwrap();
        let mut ffmpeg = Command::new("ffmpeg");
        ffmpeg.args(["-nostdin", "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=400x300:r=1"]);
        ffmpeg.args(["-frames:v", "8"]).arg(home.join("a photos/%d.png"));
        assert!(ffmpeg.status().unwrap().success());
        for (from, to) in [(1, "b trips/one/x.png"), (2, "b trips/two/y.png"), (3, "z.png")] {
            std::fs::copy(home.join(format!("a photos/{from}.png")), home.join(to)).unwrap();
        }
        let env = Env {
            desktop: desktop::Dirs {
                home: home.clone(),
                config_home: at.join("config"),
                data_home: at.join("data"),
                ..desktop::Dirs::default()
            },
            ops: ops::Dirs { data: at.join("data"), mounts: Vec::new() },
            cache: at.join("cache"),
            settings: at.join("config/files"),
            runtime: at.join("run"),
            program: at.join("files"),
        };
        let mut ui = Ui::new(SCREEN.w, SCREEN.h);
        let app = build(&mut ui, env, home.clone());
        let screen = HeadlessTerminal::new(SCREEN).unwrap();
        let terminal = screen.handle();
        // it says who it is, so that the tests don't depend on where they run
        let keeper = keeps.then(|| Keeper::new(screen.handle()));
        if !keeps {
            terminal.input(b"\x1bP>|foot(1.2)\x1b\\");
        }
        ui.connect(screen).unwrap();
        ui.set_clock(Clock::Virtual(Duration::ZERO));
        Self { ui, app, terminal, home, keeper, missing: 0, signs: HashSet::new() }
    }

    /// What is seen from now until `done`, and until nothing changes any more after that.
    fn watch(&mut self, what: &str, done: impl Fn(&Self) -> bool) -> Vec<Vec<Cell>> {
        self.watch_on(REST, what, done)
    }

    /// The same, and only so many frames without a change.
    fn watch_on(
        &mut self,
        rest: usize,
        what: &str,
        done: impl Fn(&Self) -> bool,
    ) -> Vec<Vec<Cell>> {
        let mut frames = vec![self.ui.screen().cells().to_vec()];
        let (begun, mut still) = (Instant::now(), 0);
        while still < rest {
            assert!(begun.elapsed() < Duration::from_secs(20), "no {what}:\n{}", self.words());
            self.ui.clock_mut().advance(BEAT);
            self.ui.turn(&mut self.app);
            self.ui.drain();
            self.look_for_pictures();
            let now = self.ui.screen().cells();
            let same = now == frames[frames.len() - 1];
            if !same {
                frames.push(now.to_vec());
            }
            still = if same && done(self) { still + 1 } else { 0 };
            std::thread::sleep(Duration::from_millis(1));
        }
        frames
    }

    /// Counts what the terminal can't show of this frame.
    fn look_for_pictures(&mut self) {
        let Some(keeper) = &mut self.keeper else {
            self.terminal.take_output();
            return;
        };
        let had = keeper.there.clone();
        keeper.hear();
        // what came with this frame may take the terminal until after it
        let lacks = |id: &u32| !had.contains(id) || !keeper.there.contains(id);
        let cells = self.ui.screen().cells();
        self.missing += cells.iter().filter_map(pictured).filter(lacks).count();
        // as pictures they are painted only where shapes are drawn
        for sign in views::signs(&self.app, &self.ui) {
            let sign = sign.map(number);
            self.missing += usize::from(sign.is_none_or(|id| lacks(&id)));
            self.signs.extend(sign);
        }
    }

    /// Presses a key and films what comes of it, `words` at the end.
    fn press(&mut self, key: KeyEvent, words: &str) -> Blinks {
        self.ui.dispatch_key(&mut self.app, &key);
        let frames = self.watch(words, |film| film.words().contains(words));
        assert!(frames.len() > 1, "{key:?} did nothing");
        blinks(&frames)
    }

    fn words(&self) -> String {
        (0..SCREEN.h).map(|y| self.ui.screen().row_text(y).trim_end().to_owned() + "\n").collect()
    }

    /// Waits until this many small pictures are made and these folders show theirs.
    fn made(&mut self, count: usize, folders: &[&str]) {
        self.watch("small pictures", |film| {
            let cache = film.home.with_file_name("cache/thumbnails");
            // of whatever size the cells ask for
            let sizes = std::fs::read_dir(cache).into_iter().flatten().flatten();
            let made: usize = sizes
                .filter_map(|size| std::fs::read_dir(size.path()).ok())
                .map(|all| all.flatten().count())
                .sum();
            let risen = |name: &&str| {
                film.app.peeks.held.get(&film.home.join(name)).is_some_and(|held| {
                    held.made.is_some() && held.rise == 1.0 && !held.photos.is_empty()
                })
            };
            made >= count && folders.iter().all(risen)
        });
    }
}

fn of(key: Key) -> KeyEvent {
    KeyEvent::of(key)
}

#[test]
fn a_folder_seen_before_comes_in_one_frame() {
    let mut film = Film::new("blinks-folders", false);
    film.app.set_side(&mut film.ui, false);
    let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
    film.app.update(&mut film.ui, Msg::Set(view, "grid".to_owned()));
    // z.png and those "a photos" shows, then all in there, then those of the two in "b trips"
    film.made(4, &["a photos"]);
    film.press(of(Key::Enter), "8 items");
    film.made(9, &[]);
    film.press(of(Key::Backspace), "4 items");
    film.press(of(Key::Right), "4 items");
    film.press(of(Key::Enter), "2 items");
    film.made(11, &["b trips/one", "b trips/two"]);
    film.press(of(Key::Backspace), "4 items");

    let mut all = Vec::new();
    for (key, words) in [
        (of(Key::Enter), "2 items"),
        (of(Key::Backspace), "4 items"),
        (of(Key::Left), "4 items"),
        (of(Key::Enter), "8 items"),
        (of(Key::Backspace), "4 items"),
        (of(Key::Enter), "8 items"),
        (KeyEvent { ctrl: true, ..KeyEvent::of_char('1') }, "Modified"),
        (KeyEvent { ctrl: true, ..KeyEvent::of_char('2') }, "8 items"),
    ] {
        all.push((key, words, film.press(key, words)));
    }
    all.retain(|(.., blinks)| *blinks != NONE);
    assert!(all.is_empty(), "{all:#?}");
}

#[test]
fn a_second_half_comes_and_goes_in_one_frame_and_changes_alone() {
    let mut film = Film::new("blinks-halves", false);
    film.app.set_side(&mut film.ui, false);
    let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
    film.app.update(&mut film.ui, Msg::Set(view, "grid".to_owned()));
    film.made(4, &["a photos"]);
    film.press(of(Key::Enter), "8 items");
    film.made(9, &[]);
    film.press(of(Key::Backspace), "4 items");

    let mut all = Vec::new();
    // the other half has the cursor on the first, too
    for (key, two, folder) in [
        (Key::F3, true, "home"),
        (Key::Enter, true, "a photos"),
        (Key::Tab, true, "home"),
        (Key::Enter, true, "a photos"),
        (Key::Backspace, true, "home"),
        (Key::F3, false, "home"),
        (Key::F3, true, "home"),
        // back to the left half: the right one folds away otherwise than the left did
        (Key::Tab, true, "home"),
        (Key::F3, false, "home"),
        (Key::F3, true, "home"),
    ] {
        film.ui.dispatch_key(&mut film.app, &of(key));
        let frames = film.watch(folder, |film| film.app.before.is_none());
        let tab = film.app.tab();
        assert_eq!((tab.other.is_some(), tab.folder.path().ends_with(folder)), (two, true));
        assert!(frames.len() > 1, "{key:?} did nothing");
        all.push((key, folder, blinks(&frames)));
        // half a change blinks nowhere, and is seen all the same
        if key == Key::F3 {
            assert_eq!(frames.len(), 2, "F3 took more than a frame, to {two}");
        }
    }
    all.retain(|(.., blinks)| *blinks != NONE);
    assert!(all.is_empty(), "{all:#?}");
}

#[test]
fn photos_in_one_half_stay_while_folders_open_in_the_other() {
    let mut film = Film::new("blinks-beside", false);
    film.app.set_side(&mut film.ui, false);
    let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
    film.app.update(&mut film.ui, Msg::Set(view, "grid".to_owned()));
    film.made(4, &["a photos"]);
    film.ui.dispatch_key(&mut film.app, &of(Key::F3));
    film.watch("two halves", |film| film.app.before.is_none());
    let photos: Vec<PathBuf> =
        (1..=8).map(|n| film.home.join(format!("a photos/{n}.png"))).collect();
    let missing = |film: &Film| {
        photos.iter().filter(|path| film.app.pictures.of(path).is_none()).cloned().collect()
    };
    let left = film.ui.rect(film.app.panes.folder[0]);
    let of_left = |frames: Vec<Vec<Cell>>| -> Vec<Vec<Cell>> {
        let rows = |frame: &Vec<Cell>| {
            let row = |y| (y * SCREEN.w + left.x) as usize..(y * SCREEN.w + left.right()) as usize;
            (left.y..left.bottom()).flat_map(|y| frame[row(y)].to_vec()).collect()
        };
        frames.iter().map(rows).collect()
    };
    let there = |film: &Film| film.app.before.is_none();

    // the left has yet to have its photos made
    film.ui.dispatch_key(&mut film.app, &of(Key::Enter));
    film.watch_on(1, "folder of photos", there);
    film.ui.dispatch_key(&mut film.app, &of(Key::Tab));
    film.watch_on(1, "right half", there);
    film.ui.dispatch_key(&mut film.app, &of(Key::Right));
    let begun: Vec<PathBuf> = missing(&film);
    assert!(!begun.is_empty(), "nothing to wait for");
    let mut frames = Vec::new();
    for key in [Key::Enter, Key::Enter, Key::Backspace] {
        film.ui.dispatch_key(&mut film.app, &of(key));
        let asked: Vec<PathBuf> = film.app.pictures.asked();
        let given_up = missing(&film).into_iter().find(|path| !asked.contains(path));
        assert_eq!(given_up, None, "{key:?}");
        frames.extend(film.watch_on(1, "next folder", there));
    }
    frames.extend(film.watch("photos", |film| Vec::<PathBuf>::is_empty(&missing(film))));
    assert_eq!(blinks(&of_left(frames)), NONE);

    // and now it has them all
    film.made(11, &["b trips/one", "b trips/two"]);
    for key in [Key::Enter, Key::Backspace, Key::Right, Key::Enter, Key::Backspace, Key::Backspace]
    {
        film.ui.dispatch_key(&mut film.app, &of(key));
        let frames = film.watch("next folder", there);
        assert!(frames.len() > 1, "{key:?} did nothing");
        assert_eq!(blinks(&frames), NONE, "{key:?}");
        let mut left = of_left(frames);
        left.dedup();
        assert_eq!(left.len(), 1, "{key:?} changed the other half");
    }
}

#[test]
fn a_key_that_scrolls_photos_brings_them_in_one_frame() {
    let mut film = Film::new("blinks-keys", false);
    film.app.set_side(&mut film.ui, false);
    for (name, word) in [("view", "grid"), ("grid-size", "huge")] {
        let at = settings::OPTIONS.iter().position(|option| option.name == name).unwrap();
        film.app.update(&mut film.ui, Msg::Set(at, word.to_owned()));
    }
    film.watch("folder", |film| film.words().contains("4 items"));
    // so many that whole rows are out of view
    let photo = |home: &Path, n: usize| home.join(format!("a photos/{n}.png"));
    for n in 9..=16 {
        std::fs::copy(photo(&film.home, n - 8), photo(&film.home, n)).unwrap();
    }
    film.press(of(Key::Enter), "16 items");
    let across = film.app.tab().across.unsigned_abs();
    // the top shows a part of the third row, the end two whole ones
    let (first, last) = (1..=3 * across, (15 / across - 1) * across + 1..=16);
    let has = |film: &Film, mut photos: std::ops::RangeInclusive<usize>| {
        photos.all(|n| film.app.pictures.of(&photo(&film.home, n)).is_some())
    };
    film.ui.dispatch_key(&mut film.app, &of(Key::End));
    film.watch("last photos", |film| has(film, last.clone()));
    film.ui.dispatch_key(&mut film.app, &of(Key::Home));
    film.watch("first photos", |film| has(film, first.clone()));
    // as after a start: all are in the cache, and none but those at the top were shown yet
    film.app.pictures.forget();
    film.ui.dispatch_key(&mut film.app, &of(Key::Right));
    film.watch("photos", |film| has(film, first.clone()));
    assert!(!has(&film, 16..=16), "nothing to bring in");

    film.ui.dispatch_key(&mut film.app, &of(Key::End));
    assert!(film.app.before.is_some(), "what was there stays");
    let frames = film.watch("photos", |film| film.app.before.is_none());
    assert_eq!(blinks(&frames), NONE);
    // photos on their way hold up no key that stays in view
    film.app.pictures.forget();
    film.ui.dispatch_key(&mut film.app, &of(Key::Left));
    assert!(film.app.before.is_none());
    // and one that is held doesn't make the wait any longer
    for key in [Key::PageUp, Key::Home] {
        film.ui.dispatch_key(&mut film.app, &of(key));
        assert!(film.app.before.is_some(), "{key:?}");
        film.ui.clock_mut().advance(Duration::from_millis(60));
    }
    film.ui.turn(&mut film.app);
    assert!(film.app.before.is_none(), "still waiting after 120 ms");
}

#[test]
fn a_preview_stays_until_the_next_one_is_there() {
    let mut film = Film::new("blinks-preview", false);
    let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
    film.app.update(&mut film.ui, Msg::Set(view, "details".to_owned()));
    film.app.set_side(&mut film.ui, true);
    film.watch("folder", |film| film.words().contains("4 items"));
    // the size is known once the whole picture is there
    film.press(of(Key::Enter), "1.png  400");
    let blocks = |film: &Film| film.ui.screen().cells().iter().any(|cell| cell.ch() == '▀');
    film.watch("picture", blocks);

    let mut all = Vec::new();
    for name in ["2.png  400", "3.png  400", "4.png  400"] {
        all.push((name, film.press(of(Key::Down), name)));
    }
    // two at once: the one between is left out
    film.ui.dispatch_key(&mut film.app, &of(Key::Down));
    all.push(("6.png", film.press(of(Key::Down), "6.png  400")));
    let (from, to) = (film.home.join("z.png"), film.home.join("a photos/6.png"));
    std::fs::copy(from, to).unwrap();
    all.push(("written", blinks(&film.watch("picture", blocks))));
    // the whole picture takes the place of the small one, and what is known of it comes then
    all.retain(|(_, blinks)| (blinks.emptied, blinks.back) != (0, 0));
    assert!(all.is_empty(), "{all:#?}");
}

#[test]
fn a_folders_sign_stays_until_the_next_one_is_there() {
    let mut film = Film::new("blinks-signs", true);
    film.app.set_side(&mut film.ui, false);
    let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
    film.app.update(&mut film.ui, Msg::Set(view, "grid".to_owned()));
    film.made(4, &["a photos"]);
    film.press(of(Key::Right), "4 items");
    film.ui.dispatch_key(&mut film.app, &of(Key::Enter));
    let folders = ["b trips/one", "b trips/two"];
    // the first signs of all have none to stand in for them
    (film.missing, film.signs) = (0, HashSet::new());
    film.made(6, &folders);
    // each step of the photos' way up is a picture of its own
    assert!(film.signs.len() > 2 * folders.len(), "{} signs", film.signs.len());
    let small = settings::OPTIONS.iter().position(|option| option.name == "grid-size").unwrap();
    film.app.update(&mut film.ui, Msg::Set(small, "small".to_owned()));
    film.watch("smaller signs", |_| true);
    film.press(of(Key::Backspace), "4 items");
    assert_eq!(film.missing, 0);
}

#[test]
fn folders_keep_their_signs_until_their_tiles_change_size() {
    let mut film = Film::new("blinks-sizes", true);
    film.app.set_side(&mut film.ui, false);
    for (name, word) in [("view", "grid"), ("grid-size", "large")] {
        let at = settings::OPTIONS.iter().position(|option| option.name == name).unwrap();
        film.app.update(&mut film.ui, Msg::Set(at, word.to_owned()));
    }
    film.made(4, &["a photos"]);
    film.watch("the last step of the photos up", |_| true);
    let width = |film: &Film| {
        let path = film.home.join("a photos");
        film.app.peeks.held[&path].made.as_ref().unwrap().0.size.w
    };
    let mut widths = vec![width(&film)];
    let signs = |film: &Film| -> Vec<Option<u32>> {
        views::signs(&film.app, &film.ui).into_iter().map(|sign| sign.map(number)).collect()
    };
    for _ in 0..2 {
        let before = signs(&film);
        film.ui.dispatch_key(&mut film.app, &of(Key::F3));
        let begun = Instant::now();
        while film.app.before.is_some() {
            assert!(begun.elapsed() < Duration::from_secs(20), "{}", film.words());
            assert_eq!(signs(&film), before, "another picture in the tiles from before");
            // no time passes, so that it waits for the pictures however long they take here
            film.ui.turn(&mut film.app);
            film.ui.drain();
            film.look_for_pictures();
            std::thread::sleep(Duration::from_millis(1));
        }
        let after = signs(&film);
        assert_ne!(after, before);
        film.watch("the same signs", |_| true);
        assert_eq!(signs(&film), after, "painted once more after the change");
        widths.push(width(&film));
    }
    assert!(widths[1] < widths[0] && widths[2] == widths[0], "{widths:?}");
}

#[test]
fn what_is_dragged_goes_pale_and_a_folder_opens_without_a_blink() {
    for keeps in [true, false] {
        let mut film = Film::new(if keeps { "blinks-drag" } else { "blinks-drag-blocks" }, keeps);
        let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
        film.app.update(&mut film.ui, Msg::Set(view, "grid".to_owned()));
        film.made(4, &["a photos"]);
        let find = |film: &Film, name: &str| {
            let rows = (0..SCREEN.h).map(|y| (film.ui.screen().row_text(y), y));
            let found = rows.filter_map(|(row, y)| Some((row.find(name)?, row, y))).last();
            let (at, row, y) = found.unwrap_or_else(|| panic!("no {name}:\n{}", film.words()));
            (row[..at].chars().count() as i32, y)
        };
        let ((x, y), onto) = (find(&film, "z.png"), find(&film, "a photos"));
        let (photo, folder) = (film.home.join("z.png"), film.home.join("a photos"));
        let mouse = |film: &mut Film, kind, (x, y)| {
            let (px, py, button) = (-1, -1, 0);
            let (shift, ctrl, alt) = (false, false, false);
            let event = MouseEvent { x, y, button, kind, px, py, shift, ctrl, alt };
            film.ui.dispatch_mouse(&mut film.app, &event);
        };
        mouse(&mut film, MouseKind::Press, (x, y));
        film.watch_on(5, "press", |_| true);
        film.missing = 0;
        mouse(&mut film, MouseKind::Motion, (x + 1, y));
        // under the names, where the look at the pointer covers neither
        mouse(&mut film, MouseKind::Motion, (x, SCREEN.h - 2));
        film.watch_on(20, "paler picture", |film| film.app.pales.of(&photo).is_some());
        assert!(film.app.is_pale(&photo));
        mouse(&mut film, MouseKind::Motion, onto);
        film.watch_on(20, "open folder", |film| film.app.openness(&folder) == 1.0);
        film.ui.cancel_drag();
        film.watch_on(20, "end", |film| film.app.ajar.is_empty());
        assert!(!film.app.is_pale(&photo) && film.app.pales.of(&photo).is_none());
        assert_eq!(film.missing, 0, "keeps: {keeps}");
    }
}

#[test]
fn folders_go_along_with_the_desktop_s_accent_and_never_lack_their_pictures() {
    let mut film = Film::new("blinks-accent", true);
    film.app.set_side(&mut film.ui, false);
    let view = settings::OPTIONS.iter().position(|option| option.name == "view").unwrap();
    film.app.update(&mut film.ui, Msg::Set(view, "grid".to_owned()));
    film.made(4, &["a photos"]);
    film.watch("the last step of the photos up", |_| true);
    (film.missing, film.signs) = (0, HashSet::new());

    let color = Color::rgb(90, 200, 120);
    let fade = Duration::from_millis(200);
    let accent = desk::accent::Accent { color, others: None, fade };
    film.app.update(&mut film.ui, Msg::Desk(desk::News::Accent(accent)));
    let tones = Tones::of(color, film.ui.theme(), 0.0);
    film.watch("the folders in the accent", |film| {
        let own = &film.app.peeks.held[&film.home.join("a photos")].made;
        let plain = &film.app.peeks.plain;
        own.as_ref().is_some_and(|(look, _)| look.tones == tones)
            && plain.iter().all(|(look, picture)| look.tones == tones && picture.is_some())
    });
    assert_eq!(film.ui.theme().accent, color);
    assert_eq!(film.missing, 0);
    // on the way there as well, and only so often: each step is a picture of each
    assert!((8..=60).contains(&film.signs.len()), "{} signs", film.signs.len());
}
