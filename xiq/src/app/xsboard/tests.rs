use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::protocol::wl_surface::WlSurface;

use super::keys::For;
use super::view::layout;
use super::*;
use crate::app::stand::Place;
use crate::app::standing::PAD;
use crate::services::compositor::{Backend, CompState, Setting, WinAction};
use crate::services::xlip::song::File;
use crate::services::xsboard::take::Taken;

/// xic as far as its settings go: what it was asked for, and whether it takes
/// that.
#[derive(Default)]
struct Xic {
    settings: Vec<Setting>,
    asked: Rc<RefCell<Vec<String>>>,
    state: CompState,
}

impl Backend for Xic {
    fn name(&self) -> &'static str {
        "xic"
    }
    fn fd(&self) -> std::os::fd::RawFd {
        -1
    }
    fn on_readable(&mut self) -> std::io::Result<bool> {
        Ok(false)
    }
    fn state(&self) -> &CompState {
        &self.state
    }
    fn focus_workspace(&self, _: i64) {}
    fn focus_window(&self, _: &str) {}
    fn window_action(&self, _: &str, _: WinAction) {}
    fn titles_on(&self, _: &WlSurface) {}
    fn settings(&self) -> &[Setting] {
        &self.settings
    }
    fn set_setting(&self, name: &str, value: &str) {
        assert_eq!(name, "shell-keys");
        self.asked.borrow_mut().push(value.into());
    }
}

type Asked = Rc<RefCell<Vec<String>>>;

/// xic with those keys for us, and Mod+Shift+P for a clip.
fn has(app: &mut AppState, asked: &Asked, keys: &str) {
    let setting = |name: &str, value: &str| Setting { name: name.into(), value: value.into(), takes: String::new(), shape: "text".into(), default: None, kept: false };
    app.backend = Some(Box::new(Xic { settings: vec![setting("shell-keys", keys), setting("clip-key", "Mod+Shift+P")], asked: asked.clone(), ..Default::default() }));
    app.xsboard_heard();
}

fn pad(id: u32, name: &str, key: Option<&str>) -> Pad {
    Pad { id, name: name.into(), key: key.map(String::from), volume: 100, length: 4.0, from: 0.0, to: 4.0, level: 0.0, again: Again::Over }
}

/// A folder of its own, that is gone with the test.
struct Shelf(PathBuf);

impl std::ops::Drop for Shelf {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A monitor with the board open on it: a horn on Num1, a drum on Num2, and a
/// third sound that has no key.
fn app(name: &str) -> (AppState, Shelf) {
    let shelf = Shelf(std::env::temp_dir().join(format!("xiq-app-board-{name}-{}", std::process::id())));
    std::fs::create_dir_all(&shelf.0).unwrap();
    let mut app = AppState::default();
    let (sock, peer) = std::os::unix::net::UnixStream::pair().unwrap();
    std::mem::forget(peer);
    let backend = wayland_client::backend::Backend::connect(sock).unwrap();
    let mut out = Out::new(<WlOutput as wayland_client::Proxy>::inert(backend.downgrade()));
    (out.geom_w, out.geom_h, out.screen_w) = (1920, 1080, 1920);
    app.outs.push(out);
    app.xsboard.dir = Some(shelf.0.clone());
    app.xsboard.board.pads = vec![pad(1, "Horn", Some("Num1")), pad(2, "Drum", Some("Num2")), pad(3, "Hello there", None)];
    for id in 1..=3 {
        // Four seconds of nothing.
        let mut wav = b"RIFF\0\0\0\0WAVEdata".to_vec();
        wav.extend((48_000u32 * 4 * 4).to_le_bytes());
        wav.resize(wav.len() + 48_000 * 4 * 4, 0);
        std::fs::write(file(&shelf.0, id), wav).unwrap();
    }
    app.xsboard.panel = Some(Panel::new(0, Some(1)));
    app.xsboard.panel.as_mut().unwrap().ext = Tween::new(1.0, 0.1);
    (app, shelf)
}

fn panel(app: &mut AppState) -> &mut Panel {
    app.xsboard.panel.as_mut().unwrap()
}

fn fonts() -> FontSet {
    let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
    FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
}

fn drawn(app: &AppState, screen: (u32, u32)) -> (Shape, Vec<Hit>) {
    let shape = Shape::on(screen, &app.panels);
    (shape, layout(&app.xsboard.board, app.xsboard.panel.as_ref().unwrap(), &shape, None, &fonts()).1)
}

/// Presses what `act` is on, at a share of its track.
fn press(app: &mut AppState, act: Act, share: f64) {
    let hits = drawn(app, (1920, 1080)).1;
    let hit = *hits.iter().find(|h| h.target == Target::Board(act)).unwrap_or_else(|| panic!("no {act:?}"));
    app.xsboard_press(hit, hit.track.x as f64 + share * hit.track.w as f64);
}

fn key_of(app: &AppState, id: u32) -> Option<&str> {
    app.xsboard.board.pad(id).unwrap().key.as_deref()
}

/// Which are heard: by those who hear the microphone, and by the user.
fn heard(app: &AppState) -> (Vec<u32>, Vec<u32>) {
    (app.xsboard.engine.told(), app.xsboard.engine.heard().iter().map(|h| h.id).collect())
}

#[test]
fn a_key_has_everyone_hear_its_sound() {
    let (mut app, _shelf) = app("plays");
    app.xsboard.panel = None;
    app.xsboard_pressed("Num2");
    app.xsboard_pressed("Num1");
    app.xsboard_pressed("Num9");
    assert_eq!(heard(&app), (vec![2, 1], vec![2, 1]));
    app.xsboard.board.stop = Some("Num0".into());
    app.xsboard_pressed("Num0");
    assert_eq!(heard(&app), (vec![], vec![]));
}

#[test]
fn pressed_again_it_does_what_was_chosen() {
    for (again, count) in [(Again::Over, 1), (Again::Stop, 0), (Again::Both, 2)] {
        let (mut app, _shelf) = app("again");
        press(&mut app, Act::Again(again as u8), 0.5);
        app.xsboard_pressed("Num1");
        app.xsboard_pressed("Num1");
        assert_eq!(heard(&app).0.len(), count, "{again:?}");
        assert_eq!(Board::load(app.xsboard.dir.as_ref().unwrap()).unwrap().pad(1).unwrap().again, again);
    }
}

#[test]
fn a_new_key_is_kept_once_xic_took_it() {
    let (mut app, shelf) = app("keys");
    let asked = Asked::default();
    has(&mut app, &asked, "none");
    assert_eq!(asked.borrow_mut().drain(..).collect::<Vec<_>>(), ["Num1 Num2"]);
    // What it did not take is asked for once.
    has(&mut app, &asked, "none");
    assert!(asked.borrow().is_empty());
    has(&mut app, &asked, "Num1 Num2");
    app.pick_sound(3);
    press(&mut app, Act::Key, 0.5);
    assert_eq!(panel(&mut app).keying, Some(For::Pad(3)));
    // One that is ours does not come from the keyboard.
    app.xsboard_pressed("Num1");
    assert_eq!((asked.borrow_mut().pop().unwrap().as_str(), key_of(&app, 3), key_of(&app, 1)), ("Num2 Num1", None, Some("Num1")));
    has(&mut app, &asked, "Num2 Num1");
    assert_eq!((key_of(&app, 3), key_of(&app, 1)), (Some("Num1"), None));
    assert!(panel(&mut app).note.contains("no longer"), "{}", panel(&mut app).note);
    assert_eq!(heard(&app).0, [0; 0]);
    let kept = Board::load(&shelf.0).unwrap();
    assert_eq!(kept.pad(3).unwrap().key.as_deref(), Some("Num1"));
}

#[test]
fn a_key_that_is_in_use_changes_nothing() {
    let (mut app, _shelf) = app("used");
    let asked = Asked::default();
    has(&mut app, &asked, "Num1 Num2");
    app.try_key(For::Pad(3), "Mod+Shift+P".into());
    assert!(asked.borrow().is_empty() && panel(&mut app).note.contains("xlip"));
    app.try_key(For::Pad(1), "Q".into());
    assert_eq!(asked.borrow_mut().pop().unwrap(), "Q Num2");
    assert!(app.xsboard_active() && key_of(&app, 1) == Some("Num1"));
    app.xsboard.trying.as_mut().unwrap().since = Instant::now().checked_sub(Duration::from_secs(5)).unwrap();
    app.step_xsboard(0.01);
    assert!(app.xsboard.trying.is_none() && panel(&mut app).note.contains("in use"));
    assert_eq!(key_of(&app, 1), Some("Num1"));
    // Without xic there are none.
    app.backend = None;
    app.try_key(For::Stop, "Num0".into());
    assert!(app.xsboard.trying.is_none() && panel(&mut app).note.contains("xiq xsboard play"));
}

/// xic refuses all of them for one that does something else.
#[test]
fn a_key_that_the_user_has_for_something_else_is_not_asked_for() {
    let (mut app, _shelf) = app("bound");
    let asked = Asked::default();
    let bound = |app: &mut AppState, keys: &str, binds: &str| {
        let setting = |name: &str, value: &str| Setting { name: name.into(), value: value.into(), takes: String::new(), shape: "text".into(), default: None, kept: false };
        app.backend = Some(Box::new(Xic { settings: vec![setting("shell-keys", keys), setting("binds", binds)], asked: asked.clone(), ..Default::default() }));
        app.xsboard_heard();
        asked.borrow_mut().drain(..).collect::<Vec<_>>()
    };
    assert_eq!(bound(&mut app, "Num1 Num2", "Num2=close Num1=none"), ["Num1"]);
    app.try_key(For::Pad(3), "Num2".into());
    assert!(asked.borrow().is_empty() && panel(&mut app).note.contains("shortcut of yours"));
    // It is refused still, and only asked for again as other keys changed.
    assert!(bound(&mut app, "none", "Num2=close Num1=none").is_empty());
    assert_eq!(bound(&mut app, "none", "Num2=close"), ["Num1"]);
    assert_eq!(bound(&mut app, "Num1", "none"), ["Num1 Num2"]);
    app.xsboard_take(&[(Some(1), None), (Some(2), Some("Num5".into())), (None, Some("Num0".into()))]);
    assert_eq!((key_of(&app, 1), key_of(&app, 2), app.xsboard.board.stop.as_deref()), (None, Some("Num5"), Some("Num0")));
    assert_eq!(asked.borrow_mut().pop().unwrap(), "Num5 Num0");
}

#[test]
fn the_keys_are_given_back_while_they_are_switched_off() {
    let (mut app, _shelf) = app("off");
    let asked = Asked::default();
    has(&mut app, &asked, "Num1 Num2");
    press(&mut app, Act::Keys, 0.5);
    assert_eq!(asked.borrow_mut().pop().unwrap(), "none");
    has(&mut app, &asked, "none");
    // A new key switches them on.
    app.try_key(For::Stop, "Num0".into());
    assert_eq!(asked.borrow_mut().pop().unwrap(), "Num1 Num2 Num0");
    has(&mut app, &asked, "Num1 Num2 Num0");
    assert!(app.xsboard.board.on && app.xsboard.board.stop.as_deref() == Some("Num0"));
    press(&mut app, Act::NoStopKey, 0.5);
    assert_eq!(asked.borrow_mut().pop().unwrap(), "Num1 Num2");
}

fn found(app: &mut AppState) {
    let file = |name: &str| File { path: format!("/m/{name}.mp3").into(), name: name.into(), folder: "Music".into(), saved: 1 };
    panel(app).adding.as_mut().unwrap().all = Some(vec![file("Airhorn"), file("Drum roll")]);
}

#[test]
fn a_file_is_listened_to_by_the_user_alone_and_then_taken() {
    let (mut app, shelf) = app("adding");
    app.xsboard.worker = Worker::spawn();
    press(&mut app, Act::Add, 0.5);
    found(&mut app);
    for t in ["d", "r"] {
        app.xsboard_key(Key::Text(t.into()));
    }
    app.xsboard_key(Key::Enter);
    let asked = panel(&mut app).adding.as_ref().unwrap().asked.clone();
    assert_eq!(asked.as_deref(), Some(Path::new("/m/Drum roll.mp3")));
    let sound = || Ok(Taken { length: 2.0, from: 0.1, to: 1.9, level: -3.0 });
    // Not the one that is wanted: its file is gone.
    std::fs::write(file(&shelf.0, 9), "").unwrap();
    app.xsboard.taken(9, "Airhorn".into(), sound());
    assert!(app.xsboard.board.pads.len() == 3 && !file(&shelf.0, 9).exists());
    app.xsboard.taken(4, "Drum roll".into(), sound());
    let new = app.xsboard.board.pads.last().unwrap();
    assert_eq!((new.id, new.name.as_str(), new.from, new.level), (4, "Drum roll", 0.1, -3.0));
    // The next key is its key.
    let p = panel(&mut app);
    assert!(p.adding.is_none() && p.picked == Some(4) && p.keying == Some(For::Pad(4)));
    assert_eq!(Board::load(&shelf.0).unwrap().pads.len(), 4);
}

#[test]
fn what_cannot_be_taken_is_said_and_another_can_be() {
    let (mut app, _shelf) = app("silent");
    app.xsboard.worker = Worker::spawn();
    app.xsboard_act(Act::Add);
    found(&mut app);
    app.xsboard_act(Act::Take(0));
    app.xsboard.taken(4, "Airhorn".into(), Err("There is no sound in that".into()));
    let p = panel(&mut app);
    assert!(p.note.contains("no sound") && p.adding.as_ref().unwrap().asked.is_none());
    // Asked for and given up, its number is not another's: it may be written
    // still.
    app.xsboard_act(Act::Take(1));
    assert_eq!(panel(&mut app).taking, Some(5));
    app.xsboard_key(Key::Escape);
    assert!(app.xsboard.is_open() && panel(&mut app).adding.is_none() && panel(&mut app).taking.is_none());
    app.xsboard_act(Act::Add);
    found(&mut app);
    app.xsboard_act(Act::Take(1));
    assert_eq!(panel(&mut app).taking, Some(6));
}

#[test]
fn its_ends_are_pulled_and_it_is_as_loud_as_it_is_set() {
    let (mut app, shelf) = app("pulled");
    press(&mut app, Act::Start, 0.0);
    let track = panel(&mut app).hold.unwrap().track;
    assert!(app.xsboard_motion(track.x as f64 + track.w as f64 * 0.25));
    assert!(app.xsboard_release() && !app.xsboard_release());
    press(&mut app, Act::Volume, 0.75);
    app.xsboard_release();
    press(&mut app, Act::Others, 0.49);
    app.xsboard_release();
    let board = Board::load(&shelf.0).unwrap();
    let pad = board.pad(1).unwrap();
    assert!((pad.from - 1.0).abs() < 0.02 && pad.to == 4.0, "{pad:?}");
    assert_eq!((pad.volume, board.others), (150, 100));
    // Not by touching it.
    press(&mut app, Act::Start, 0.0);
    app.xsboard_release();
    assert_eq!(app.xsboard.board.pad(1).unwrap().from, pad.from);
    // From where the wave is pressed, only for the user.
    press(&mut app, Act::Wave, 0.5);
    let heard = app.xsboard.engine.heard();
    assert!(app.xsboard.engine.told().is_empty() && (heard[0].lasts - 2.0).abs() < 0.02);
}

#[test]
fn one_is_renamed_and_one_is_gone_after_a_question() {
    let (mut app, shelf) = app("gone");
    press(&mut app, Act::Name, 0.5);
    app.xsboard_key(Key::BackAll);
    for t in ["B", "e", "e", "p"] {
        app.xsboard_key(Key::Text(t.into()));
    }
    app.xsboard_key(Key::Enter);
    assert_eq!(app.xsboard.board.pad(1).unwrap().name, "Beep");
    app.xsboard_key(Key::Delete);
    app.xsboard_key(Key::Escape);
    assert!(app.xsboard.is_open() && app.xsboard.board.pads.len() == 3);
    app.xsboard_key(Key::Delete);
    press(&mut app, Act::Yes, 0.5);
    assert_eq!((app.xsboard.board.pads.len(), panel(&mut app).picked), (2, Some(2)));
    assert!(!file(&shelf.0, 1).exists() && file(&shelf.0, 2).exists());
    app.xsboard_key(Key::Right);
    assert_eq!(panel(&mut app).picked, Some(3));
    app.xsboard_key(Key::Right);
    app.xsboard_key(Key::Down);
    assert_eq!(panel(&mut app).picked, Some(3));
}

#[test]
fn a_command_plays_one_by_its_name() {
    let (mut app, _shelf) = app("command");
    let play = |app: &mut AppState, name: &str| app.xsboard_cmd(BoardCmd::Play(name.into()));
    assert_eq!(play(&mut app, "hello"), Ok("playing".into()));
    assert_eq!(play(&mut app, "DRUM"), Ok("playing".into()));
    assert!(play(&mut app, "nothing").is_err());
    assert_eq!(heard(&app).0, [3, 2]);
    assert_eq!(app.xsboard_cmd(BoardCmd::Stop), Ok("stopped".into()));
    assert!(heard(&app).0.is_empty());
}

#[test]
fn it_gives_way_to_the_settings_and_comes_back() {
    let (mut app, _shelf) = app("way");
    let steps = |app: &mut AppState| (0..100).for_each(|_| _ = app.step_xsboard(0.02));
    app.settings = Some(0);
    assert!(app.xsboard_active());
    steps(&mut app);
    assert!(!app.xsboard.is_open() && app.xsboard.panel.is_some() && !app.xsboard_active());
    app.settings = None;
    assert!(app.xsboard_active());
    steps(&mut app);
    assert!(app.xsboard.is_open());
    // xlip opens where it is.
    app.close_xsboard();
    steps(&mut app);
    assert!(app.xsboard.panel.is_none() && !app.xsboard_active());
}

#[test]
fn everything_is_inside_and_can_be_reached() {
    let (mut app, _shelf) = app("reach");
    app.xsboard.board.stop = Some("Mod+Ctrl+Alt+Shift+NumDivide".into());
    app.xsboard.board.pads[0].from = 3.9;
    let screens = [(1280, 800), (1366, 768), (1920, 1080), (2560, 1440)];
    let many: Vec<Pad> = (10..40).map(|id| pad(id, "A sound with quite a long name that has no end", Some("Num1"))).collect();
    for (screen, place, full) in screens.into_iter().flat_map(|s| Place::ALL.into_iter().flat_map(move |p| [false, true].map(|f| (s, p, f)))) {
        app.panels.spots[Which::Xsboard as usize] = place.into();
        app.xsboard.board.pads.truncate(3);
        if full {
            app.xsboard.board.pads.extend(many.iter().cloned());
        }
        for (picked, adding, asks) in [(Some(1), false, false), (Some(1), false, true), (Some(1), true, false), (None, false, false)] {
            let p = panel(&mut app);
            (p.picked, p.adding, p.asks) = (picked, adding.then(Files::default), asks);
            if adding {
                found(&mut app);
            }
            let (shape, hits) = drawn(&app, screen);
            let at = format!("{screen:?} {place:?} {full} {picked:?} {adding} {asks}");
            assert!(shape.h <= screen.1 && shape.w <= screen.0, "{at}: {shape:?}");
            let on = |r: Rect, x: u32, y: u32| (r.x..r.right()).contains(&x) && (r.y..r.bottom()).contains(&y);
            for (k, h) in hits.iter().enumerate() {
                let a = h.area;
                assert!(a.x + 8 >= PAD && a.right() <= shape.w - PAD + 8 && a.bottom() <= shape.h - PAD + 2, "{at}: {h:?} {shape:?}");
                let points = (0..a.h).step_by(2).flat_map(|y| (0..a.w).step_by(2).map(move |x| (a.x + x, a.y + y)));
                let room = points.filter(|&(x, y)| !hits[..k].iter().any(|o| on(o.area, x, y))).count() * 4;
                assert!(room >= 40 || a.h < 12, "{at}: {room} px of {h:?}");
            }
            let there = |a: Act| hits.iter().any(|h| h.target == Target::Board(a));
            let only = |acts: &[Act], is: bool| acts.iter().for_each(|a| assert_eq!(there(*a), is, "{at} {a:?}"));
            only(&[Act::Add, Act::Play(1), Act::Pick(1), Act::Others, Act::Own, Act::Keys, Act::StopKey, Act::NoStopKey], true);
            only(&[Act::Name, Act::Key, Act::NoKey, Act::Volume, Act::Wave, Act::Start, Act::End, Act::Again(2), Act::Alone], picked.is_some() && !adding);
            only(&[Act::Take(0), Act::Listen(1), Act::NoAdding], adding);
            only(&[Act::Yes, Act::No], asks);
            only(&[Act::Delete], picked.is_some() && !adding && !asks);
        }
    }
}

#[test]
fn one_further_down_is_scrolled_to() {
    let (mut app, _shelf) = app("down");
    app.xsboard.board.pads.extend((10..60).map(|id| pad(id, "a", None)));
    let there = |app: &AppState, id: u32| drawn(app, (1920, 1080)).1.iter().any(|h| h.target == Target::Board(Act::Pick(id)) && h.area.h == Grid::HIGH);
    let settle = |app: &mut AppState| (0..50).for_each(|_| _ = app.step_xsboard(0.02));
    assert!(!there(&app, 59));
    app.pick_sound(59);
    settle(&mut app);
    assert!(there(&app, 59) && !there(&app, 1));
    app.pick_sound(1);
    settle(&mut app);
    assert!(there(&app, 1));
    app.xsboard_wheel(400);
    settle(&mut app);
    assert!(there(&app, 59));
}

/// `XIQ_BOARD=FILE.ppm`: a picture of it, with XIQ_BOARD_AS one of `empty`,
/// `add` and `side`.
#[test]
fn a_picture_of_it() {
    let Ok(to) = std::env::var("XIQ_BOARD") else { return };
    crate::config::accents::of_preview();
    let (mut app, _shelf) = app("picture");
    let how = std::env::var("XIQ_BOARD_AS").unwrap_or_default();
    let names = ["Airhorn", "Bruh", "Vine boom", "Hello there", "Sad violin", "Wow", "Nope", "Windows XP", "Victory", "Among us role reveal", "Get over here", "Drum roll"];
    let keys = [Some("Num1"), Some("Num2"), Some("Num3"), Some("F9"), Some("Alt+V"), None, Some("Num4"), Some("Num5"), None, Some("Num7"), Some("Num8"), Some("Num9")];
    app.xsboard.board.pads = names.iter().zip(keys).enumerate().map(|(k, (n, key))| Pad { length: 1.3 + (k * k) as f64 * 0.9, to: 1.2 + (k * k) as f64 * 0.8, ..pad(k as u32 + 1, n, key) }).collect();
    app.xsboard.board.stop = Some("Num0".into());
    let p = panel(&mut app);
    for id in 1..=12u32 {
        let bar = |n: usize| ((n as f32 * 0.37 * id as f32).sin().abs() * 0.6 + 0.3) * (1.0 - (n as f32 / 400.0 - 0.4).abs());
        p.waves.insert(id, (0..400).map(bar).collect());
    }
    (p.picked, p.hears) = (Some(4), Some(vec!["Discord".into(), "OBS".into()]));
    p.heard = vec![Heard { id: 4, at: 3.0, lasts: 8.4 }];
    match how.as_str() {
        "empty" => (p.picked, p.heard, app.xsboard.board.pads) = (None, vec![], vec![]),
        "add" => {
            p.adding = Some(Files::default());
            found(&mut app);
        }
        "side" => app.panels.spots[Which::Xsboard as usize] = Place::Right.into(),
        _ => {}
    }
    if how != "side" {
        app.panels.spots[Which::Xsboard as usize] = Place::Middle.into();
    }
    let (shape, fonts) = (Shape::on((1920, 1080), &app.panels), fonts());
    let (content, _) = layout(&app.xsboard.board, app.xsboard.panel.as_ref().unwrap(), &shape, None, &fonts);
    let stand = Stand::new(app.panels.spot(Which::Xsboard), shape.w, shape.h);
    let ((w, h), body) = (stand.surface(), stand.body());
    let mut items = vec![stand.shape(shape.h, 1.0)];
    items.extend(content);
    crate::ui::scene::translate_items(&mut items[1..], body.x, body.y);
    let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
    fb.view().fill(0xFF_44_50_60);
    crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view());
    fb.save_ppm(&to);
}
