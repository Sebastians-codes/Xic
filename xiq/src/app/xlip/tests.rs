use std::sync::Arc;

use super::view::{date_at, fit, layout, title, PAD};
use super::*;
use crate::app::stand::{Clips, Panels, Place, Which};
use crate::config::Look;
use crate::services::xlip::edit::Cut;
use crate::services::xlip::join::Way;

pub(super) const OF: Source = Source { length: 30.0, w: 2560, h: 1600, tracks: Vec::new(), all: false, plain: false, bytes: 225_000_000 };

/// As it is in the middle of a screen so wide.
fn shape(sw: u32, tab: Tab) -> Shape {
    Shape::on((sw, 1200), &Panels::default(), tab)
}

fn fonts() -> FontSet {
    let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
    FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
}

fn panel(n: usize) -> Panel {
    let mut p = Panel::new(0, "/c".into(), HashMap::new());
    p.ext = Tween::new(1.0, 0.1);
    p.ready = true;
    let still = Arc::new(vec![0xFF33_6699; (STILL.0 * STILL.1) as usize]);
    for i in 0..n {
        let path = PathBuf::from(format!("/c/Overwatch 2026-12-24 09-05-{i:02}.mp4"));
        p.clips.push(Kept { path: path.clone(), saved: 1_000_000, bytes: OF.bytes, starred: false });
        p.found.insert(path, Some((OF, still.clone())));
    }
    p
}

/// An app with xlip open on `n` clips, and nothing outside it touched.
pub(super) fn app(n: usize) -> AppState {
    let mut app = AppState::default();
    app.xlip.panel = Some(panel(n));
    app
}

pub(super) fn edit_of(app: &AppState) -> Edit {
    app.xlip.panel.as_ref().unwrap().edit(&OF)
}

fn recorder() -> Recorder {
    Recorder { on: true, key: "Mod+Shift+P".into(), record: Some("Mod+Shift+R".into()), recording: false, seconds: "30".into(), megabits: "60".into(), sound: "all".into(), microphone: false }
}

#[test]
fn everything_is_inside_and_can_be_reached() {
    let fonts = fonts();
    for sw in [1280, 1600, 2560] {
        for n in [0, 1, 40] {
            let mut p = panel(n);
            p.mark = Some((3.0, 5.0));
            p.sel = n / 2;
            p.show_selected(true);
            let rec = recorder();
            for tab in TABS {
                p.tab = tab;
                let shape = shape(sw, tab);
                p.found.values_mut().flatten().for_each(|f| f.0.tracks = vec!["Overwatch".into(), "Discord".into()]);
                let (_, hits) = layout(&p, Rules::default(), Some(&rec), shape, None, &fonts, 1_000_000);
                for h in &hits {
                    assert!(h.area.x + 8 >= PAD && h.area.right() <= shape.w - PAD + 8 && h.area.bottom() <= shape.h, "{sw} {n}: {h:?}");
                }
                let has = |a: Act| hits.iter().any(|h| h.target == Target::Clip(a));
                assert!(TABS.into_iter().all(|t| has(t.act())));
                let settings = [Act::Record, Act::Key(false), Act::Key(true), Act::RecordNow, Act::Microphone, Act::Whose(2), Act::Days(true), Act::Gigabytes(false)];
                assert!(settings.into_iter().all(|a| has(a) == (tab == Tab::Recorder)), "{tab:?}");
                let shares = [Act::Player, Act::Copy, Act::Make, Act::Rename, Act::Delete, Act::Size(1), Act::Size(3), Act::Exact(true), Act::TypeSize, Act::Height(1), Act::Rate(1), Act::Star];
                assert!(shares.into_iter().all(|a| has(a) == (n > 0 && tab != Tab::Recorder)), "{sw} {n} {tab:?}");
                let edits = [Act::Start, Act::End, Act::Ruler, Act::StartHere, Act::Step(true), Act::Zoom(true), Act::Split];
                assert!(edits.into_iter().all(|a| has(a) == (n > 0 && tab.edits())), "{sw} {n} {tab:?}");
                let cutting = [Act::CutOut, Act::KeepOnly, Act::Hush, Act::Speed(6)];
                assert!(cutting.into_iter().all(|a| has(a) == (n > 0 && matches!(tab, Tab::Edit | Tab::Sound))), "{sw} {n} {tab:?}");
                assert_eq!((has(Act::Blocks), has(Act::AddText)), (n > 0 && tab.sort().is_some(), n > 0 && tab == Tab::Text));
                let framing = [Act::Shape(2), Act::FrameBy(true), Act::Frame, Act::FrameCorner(3)];
                assert!(framing.into_iter().all(|a| has(a) == (n > 0 && tab == Tab::Picture)), "{sw} {n} {tab:?}");
                assert_eq!(has(Act::Card(p.sel as u16)), n > 0 && tab == Tab::Clips);
                assert_eq!(has(Act::Quick(1)), n > 0 && tab == Tab::Sound);
            }
        }
    }
}

#[test]
fn nothing_that_is_pressed_overlaps_another() {
    let fonts = fonts();
    let rules = Rules { days: Some(14), gigabytes: Some(100) };
    let mut p = panel(3);
    for tab in TABS {
        p.tab = tab;
        let shape = shape(1600, tab);
        for (mark, cut) in [(None, None), (Some((3.0, 5.0)), None), (Some((0.0, 0.2)), None), (None, Some(0)), (Some((29.8, 30.0)), None)] {
            (p.mark, p.cut) = (mark, cut);
            p.change(|e, _| {
                e.cut(20.0, 21.0);
            });
            let (_, hits) = layout(&p, rules, Some(&recorder()), shape, None, &fonts, 0);
            apart(&shape, &hits);
        }
    }
}

/// Wherever it stands, either way round and however the clips are shown.
#[test]
fn it_fits_every_place_and_its_mirror_image() {
    let fonts = fonts();
    let mut p = panel(40);
    p.found.values_mut().flatten().for_each(|f| f.0.tracks = vec!["Overwatch".into(), "Discord".into()]);
    for (place, mirrored, screen) in Place::ALL.into_iter().flat_map(|p| [(p, false, (1920, 1080)), (p, true, (1366, 768)), (p, true, (2560, 1440))]) {
        let mut panels = Panels { mirrored, ..Default::default() };
        panels.spots[Which::Xlip as usize] = place.into();
        for (tab, &look) in TABS.into_iter().flat_map(|t| Clips::ALL.iter().map(move |l| (t, l))) {
            let at = format!("{place:?} {screen:?} {mirrored} {tab:?} {look:?}");
            let shape = Shape::on(screen, &panels, tab);
            assert!(shape.w <= screen.0 && shape.h <= screen.1, "{at}: {} by {}", shape.w, shape.h);
            (p.tab, p.look, p.grid) = (tab, look, (shape.content.w, shape.content.h));
            p.show_selected(true);
            let (_, hits) = layout(&p, Rules::default(), Some(&recorder()), shape, None, &fonts, 1_000_000);
            assert!(hits.iter().all(|h| h.area.x + 8 >= PAD && h.area.right() <= shape.w - PAD + 8 && h.area.bottom() <= shape.h), "{at}");
            apart(&shape, &hits);
            let clip = hits.iter().find(|h| h.target == Target::Clip(Act::Card(p.sel as u16)));
            assert_eq!(clip.is_some(), tab == Tab::Clips, "{at}");
            assert!(clip.is_none_or(|c| (c.area.x > shape.player.x) == mirrored), "{at}");
        }
    }
}

fn apart(shape: &Shape, hits: &[Hit]) {
    for (i, a) in hits.iter().enumerate() {
        for b in &hits[i + 1..] {
            let both = Rect::intersect(a.area, b.area);
            let strip = |h: &Hit| h.area.y < shape.strip.bottom() + 5 && h.area.bottom() + 5 >= shape.strip.y && h.area.x >= shape.strip.x.saturating_sub(8) && matches!(h.target, Target::Clip(Act::Strip | Act::Ruler | Act::Start | Act::End | Act::PickCut(_)));
            // Of those that are on something, they come before it.
            let on = matches!(b.target, Target::Clip(Act::Frame | Act::Blocks | Act::Block(_) | Act::Player | Act::Title(_)));
            assert!(both.w == 0 || both.h == 0 || (strip(a) && strip(b)) || on, "{a:?} {b:?}");
        }
    }
}

#[test]
fn the_large_view_fills_the_panel_and_escape_goes_back_first() {
    let mut app = app(1);
    app.xlip_key(Key::Text("f".into()));
    let shape = shape(1600, Tab::Clips);
    let p = app.xlip.panel.as_ref().unwrap();
    let (_, hits) = layout(p, Rules::default(), None, shape, None, &fonts(), 0);
    let r = hits.iter().find(|h| h.target == Target::Clip(Act::Player)).unwrap().area;
    assert!(r.w > shape.player.w * 4 / 3 && r.bottom() < shape.h, "{r:?}");
    assert!(!hits.iter().any(|h| h.target == Target::Clip(Act::Delete)));
    app.xlip_key(Key::Escape);
    assert!(!app.xlip.panel.as_ref().unwrap().large && app.xlip.is_open());
    app.xlip_key(Key::Escape);
    assert!(!app.xlip.is_open());
}

#[test]
fn a_size_the_clip_does_not_have_cannot_be_picked() {
    let fonts = fonts();
    let shape = shape(1600, Tab::Edit);
    let mut p = panel(1);
    p.tab = Tab::Edit;
    p.found.values_mut().for_each(|f| f.as_mut().unwrap().0.h = 1080);
    let (_, hits) = layout(&p, Rules::default(), None, shape, None, &fonts, 0);
    let has = |k| hits.iter().any(|h| h.target == Target::Clip(Act::Height(k)));
    assert_eq!([has(0), has(1), has(2), has(3)], [true, false, false, true]);
}

#[test]
fn a_part_marked_on_the_strip_is_cut_out_and_put_back() {
    let mut app = app(1);
    let track = Rect::new(100, 0, 300, 45);
    let hit = Hit { area: track, track, target: Target::Clip(Act::Strip) };
    app.xlip_press(hit, 150.0, 5.0);
    assert!(app.xlip_motion(250.0, 5.0) && app.xlip_release());
    assert_eq!(app.xlip.panel.as_ref().unwrap().mark, Some((5.0, 15.0)));
    app.xlip_key(Key::Text("x".into()));
    assert!(matches!(edit_of(&app).cuts[..], [Cut { from: 5.0, to: 15.0, way: Way::Cut, .. }]));
    app.xlip_act(Act::PutBack(0));
    assert_eq!(edit_of(&app), Edit::none(&OF));
}

#[test]
fn a_click_on_the_strip_marks_nothing() {
    let mut app = app(1);
    let track = Rect::new(100, 0, 300, 45);
    app.xlip_press(Hit { area: track, track, target: Target::Clip(Act::Strip) }, 250.0, 5.0);
    app.xlip_motion(252.0, 5.0);
    app.xlip_release();
    let p = app.xlip.panel.as_ref().unwrap();
    assert!(p.mark.is_none() && (p.at - 15.0).abs() < 0.3);
}

/// Each step of it once started a player of its own.
#[test]
fn dragged_along_while_it_plays_it_shows_where_it_is_and_plays_on_when_let_go() {
    let track = Rect::new(100, 0, 300, 45);
    for act in [Act::Strip, Act::Ruler, Act::Lane(0)] {
        let mut app = app(1);
        app.xlip.worker = Worker::spawn();
        app.play();
        let first = app.xlip.panel.as_ref().unwrap().turn;
        app.xlip_press(Hit { area: track, track, target: Target::Clip(act) }, 110.0, 5.0);
        for x in 111..=380 {
            app.xlip_motion(x as f64, 5.0);
            app.step_xlip(0.001);
        }
        let p = app.xlip.panel.as_ref().unwrap();
        assert!(!p.playing && (p.at - 28.0).abs() < 0.3);
        // Ended, a picture where it was pressed; the next once that has come.
        assert!((2..=6).contains(&(p.turn - first)), "{act:?}: {} times", p.turn - first);
        app.xlip_release();
        let p = app.xlip.panel.as_ref().unwrap();
        assert!(p.playing && p.seek.is_none() && (p.at - 28.0).abs() < 0.3, "{act:?}");
    }
}

#[test]
fn what_was_paused_before_or_during_a_drag_stays_so() {
    let track = Rect::new(100, 0, 300, 45);
    let hit = Hit { area: track, track, target: Target::Clip(Act::Strip) };
    for during in [false, true] {
        let mut app = app(1);
        app.xlip.worker = Worker::spawn();
        if during {
            app.play();
        }
        app.xlip_press(hit, 110.0, 5.0);
        app.xlip_motion(200.0, 5.0);
        if during {
            app.pause();
        }
        app.xlip_release();
        assert!(!app.xlip.panel.as_ref().unwrap().playing);
    }
}

/// The keyboard is on xlip, or on another surface of ours.
fn keys_on(app: &mut AppState, kind: Kind) {
    app.keyboard_entered(Some(sid(0, kind)));
}

#[test]
fn accepts_keys_only_while_it_has_the_keyboard() {
    let mut app = app(1);
    app.show_tab(Tab::Edit);
    let tab = |app: &AppState| app.xlip.panel.as_ref().unwrap().tab;
    app.on_key(Key::Escape);
    keys_on(&mut app, Kind::W(W::Cal));
    app.on_key(Key::Escape);
    assert!(app.xlip.is_open() && tab(&app) == Tab::Edit, "a key pressed elsewhere reached it");
    keys_on(&mut app, Kind::Xlip);
    app.on_key(Key::Escape);
    assert!(app.xlip.is_open() && tab(&app) == Tab::Clips);
    app.keyboard_left();
    app.on_key(Key::Escape);
    assert!(app.xlip.is_open());
    keys_on(&mut app, Kind::Xlip);
    app.on_key(Key::Escape);
    assert!(!app.xlip.is_open());
}

/// The launcher is typed into though xlip is open, here or on another monitor.
#[test]
fn a_launcher_opened_beside_it_has_the_keys() {
    let mut app = app(1);
    app.launcher.open = true;
    keys_on(&mut app, Kind::Launcher);
    app.on_key(Key::Escape);
    assert!(app.xlip.is_open() && !app.launcher.open);
}

#[test]
fn a_key_that_is_waited_for_is_not_once_the_user_works_elsewhere() {
    let mut app = app(1);
    keys_on(&mut app, Kind::Xlip);
    app.xlip.panel.as_mut().unwrap().keying = Some(false);
    app.keyboard_left();
    assert!(app.xlip.panel.as_ref().unwrap().keying.is_none());
}

#[test]
fn it_makes_way_for_the_launcher_on_its_monitor_and_comes_back() {
    let mut app = app(1);
    app.play();
    app.launcher.open = true;
    app.l_out = Some(1);
    assert!(!app.xlip_active());
    app.step_xlip(1.0);
    assert!(app.xlip.is_open(), "it was on another monitor");
    app.l_out = Some(0);
    assert!(app.xlip_active());
    for _ in 0..3 {
        app.step_xlip(1.0);
    }
    let p = app.xlip.panel.as_ref().unwrap();
    assert!(!app.xlip.is_open() && !p.playing && p.ext.value() == 0.0);
    assert!(!app.xlip_active(), "awake for nothing");
    app.launcher.open = false;
    assert!(app.xlip_active());
    for _ in 0..3 {
        app.step_xlip(1.0);
    }
    assert!(app.xlip.is_open() && app.xlip.panel.as_ref().unwrap().ext.value() == 1.0 && !app.xlip_active());
}

/// Saved while xlip is open, as it may be for a whole evening.
#[test]
fn a_clip_saved_meanwhile_is_listed_and_the_open_one_stays_so() {
    let dir = std::env::current_exe().unwrap().with_file_name(format!("xlip-meanwhile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let save = |n: u64| {
        let path = dir.join(format!("Overwatch 2026-12-25 09-05-{n:02}.mp4"));
        let file = std::fs::File::create(&path).unwrap();
        file.set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000 + n)).unwrap();
        // As if that long had passed since: a folder's time may be coarse.
        std::fs::File::open(&dir).unwrap().set_modified(std::time::UNIX_EPOCH + Duration::from_secs(1_000_000 + n)).unwrap();
        path
    };
    let mut app = AppState::default();
    app.xlip.panel = Some(Panel::new(0, dir.clone(), HashMap::new()));
    let open = |app: &AppState| app.xlip.panel.as_ref().unwrap().path().cloned();
    app.xlip_refresh();
    assert_eq!(open(&app), None);
    let first = save(1);
    app.xlip_refresh();
    assert_eq!(open(&app), Some(first.clone()));
    app.xlip.panel.as_mut().unwrap().at = 2.0;
    save(2);
    app.xlip_refresh();
    let p = app.xlip.panel.as_ref().unwrap();
    assert!(p.clips.len() == 2 && p.at == 2.0 && open(&app) == Some(first.clone()));
    // Taken away by hand, the open one is another.
    std::fs::remove_file(&first).unwrap();
    std::fs::File::open(&dir).unwrap().set_modified(std::time::UNIX_EPOCH).unwrap();
    app.xlip_refresh();
    let p = app.xlip.panel.as_ref().unwrap();
    assert!(p.clips.len() == 1 && p.at == 0.0 && open(&app).is_some_and(|o| o != first));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_size_is_typed_and_taken_back() {
    let mut app = app(1);
    for key in ["5", "0", "0"] {
        app.xlip_key(Key::Text(key.into()));
    }
    assert_eq!(edit_of(&app).quality, Quality::Megabytes(500));
    app.xlip_key(Key::Backspace);
    assert_eq!(edit_of(&app).quality, Quality::Megabytes(50));
    app.xlip_key(Key::Backspace);
    app.xlip_key(Key::Backspace);
    assert_eq!(edit_of(&app).quality, Quality::Best);
}

#[test]
fn an_untouched_clip_is_shared_itself_and_an_edited_one_only_once_made() {
    let mut app = app(1);
    assert_eq!(app.xlip.shared(), Some("/c/Overwatch 2026-12-24 09-05-00.mp4".into()));
    app.xlip_act(Act::Height(2));
    assert_eq!(app.xlip.shared(), None);
}

#[test]
fn deleting_asks_first_and_another_press_takes_the_question_back() {
    let mut app = app(2);
    app.xlip_key(Key::Delete);
    assert!(app.xlip.panel.as_ref().unwrap().ask.is_some());
    let r = Rect::new(0, 0, 9, 9);
    app.xlip_press(Hit { area: r, track: r, target: Target::Clip(Act::Speed(1)) }, 1.0, 1.0);
    assert!(app.xlip.panel.as_ref().unwrap().ask.is_none());
}

#[test]
fn a_new_name_keeps_the_time_and_stays_in_the_folder() {
    let path = Path::new("/c/Overwatch 2026-12-24 09-05-07.mp4");
    assert_eq!(renamed(path, " Best play "), Some("/c/Best play 2026-12-24 09-05-07.mp4".into()));
    assert_eq!(renamed(path, "../../etc/x"), Some("/c/etcx 2026-12-24 09-05-07.mp4".into()));
    assert_eq!(renamed(Path::new("/c/mine.mp4"), "other"), Some("/c/other.mp4".into()));
    for bad in ["", "  ", "...", "/"] {
        assert_eq!(renamed(path, bad), None, "{bad:?}");
    }
}

#[test]
fn a_clip_is_shown_by_its_game_and_its_time() {
    let of = |name: &str| title(Path::new(name));
    assert_eq!(of("/c/Overwatch 2026-12-04 09-05-07.mp4"), ("Overwatch".into(), Some("4 Dec 09:05".into())));
    assert_eq!(of("/c/holiday.mp4"), ("holiday".into(), None));
    assert_eq!(date_at("Spel åäö 2026-12-04 09-05-07 2"), Some("Spel åäö ".len()));
    // A month there is none of names no time.
    assert_eq!(of("/c/a 2026-13-04 09-05-07.mp4").1, None);
}

#[test]
fn keys_have_the_names_xic_knows() {
    let names = [(67, "F9"), (68, "F10"), (88, "F12"), (183, "F13"), (25, "P"), (11, "0"), (50, "M"), (127, "Menu")];
    for (code, name) in names {
        assert_eq!(key_name(code).as_deref(), Some(name));
    }
    assert_eq!(key_name(125), None);
}

#[test]
fn steps_end_at_both_ends() {
    assert_eq!(stepped(&DAYS, None, true), Some(1));
    assert_eq!(stepped(&DAYS, Some(1), false), None);
    assert_eq!(stepped(&DAYS, None, false), None);
    assert_eq!(stepped(&DAYS, Some(90), true), Some(90));
    assert_eq!(stepped(&BITRATES, Some(59), false), Some(40));
}

#[test]
fn a_picture_keeps_its_shape() {
    assert_eq!(fit((2560, 1600), (480, 300)), (480, 300));
    assert_eq!(fit((1920, 1080), (480, 300)), (480, 270));
    assert_eq!(fit((1080, 1920), (480, 300)).1, 300);
}

#[test]
fn a_file_is_named_as_other_programs_read_it() {
    assert_eq!(drag::uri(Path::new("/a b/ö#1.mp4")), "file:///a%20b/%C3%B6%231.mp4");
}

/// `XIQ_PREVIEW=/x.ppm XIQ_CLIPS=/dir cargo test xlip_preview -- --ignored`
#[test]
#[ignore]
fn xlip_preview() {
    let (Ok(to), Ok(dir)) = (std::env::var("XIQ_PREVIEW"), std::env::var("XIQ_CLIPS")) else { return };
    let fonts = fonts();
    let mut app = AppState::default();
    app.xlip.worker = Worker::spawn();
    let mut p = Panel::new(0, dir.into(), HashMap::new());
    p.list(&Default::default());
    app.xlip.worker.as_ref().unwrap().look(p.unseen());
    (p.ready, p.ext) = (true, Tween::new(1.0, 0.1));
    app.xlip.panel = Some(p);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) && app.xlip.panel.as_ref().is_some_and(|p| p.waves().is_none() || !p.seen()) {
        std::thread::sleep(Duration::from_millis(20));
        app.on_xlip_readable();
    }
    let sc = std::env::var("XIQ_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let p = app.xlip.panel.as_mut().unwrap();
    let tab = std::env::var("XIQ_TAB").ok().and_then(|t| t.parse::<usize>().ok()).unwrap_or(0);
    p.tab = TABS[tab % TABS.len()];
    p.change(|e, of| {
        e.set_start(of.length * 0.1);
        e.cut(of.length * 0.4, of.length * 0.5);
        e.speed = 0.5;
        e.height = Some(1080);
        e.quality = Quality::Megabytes(50);
    });
    let length = p.source().unwrap().length;
    p.at = length * 0.3;
    if let Some(m) = std::env::var("XIQ_MB").ok().and_then(|m| m.parse().ok()) {
        p.change(|e, _| e.quality = Quality::Megabytes(m));
    }
    if std::env::var_os("XIQ_TYPING").is_some() {
        (p.typing, p.typed) = (true, "3".into());
    }
    p.clips.iter_mut().skip(1).step_by(6).for_each(|c| c.starred = true);
    gallery::arrange(&mut p.clips);
    p.sel = p.newest();
    if p.tab == Tab::Edit {
        p.change(|e, _| (e.speed, e.paces) = (1.0, Vec::new()));
        p.change(|e, of| e.pace(of.length * 0.6, of.length * 0.8, 0.25));
        p.mark = Some((length * 0.6, length * 0.8));
        if std::env::var_os("XIQ_SPLIT").is_some() {
            p.change(|e, of| {
                for share in [0.2, 0.55, 0.7] {
                    e.split(of.length * share);
                }
                e.cuts[2].way = Way::Fade;
            });
            (p.mark, p.cut) = (None, Some(2));
            p.skim.look(length * 0.3);
        }
        if std::env::var_os("XIQ_CUT").is_some() {
            (p.mark, p.cut) = (None, Some(0));
            p.change_cut(|c| (c.way, c.to) = (Way::Fade, length * 0.5));
        }
    }
    if std::env::var_os("XIQ_JOIN").is_some() {
        // The others after it, the first of them at the front.
        let (path, own) = p.own().unwrap();
        let known = |c: &Kept| Some((c.path.clone(), p.found.get(&c.path)?.as_ref()?.0.clone()));
        let others: Vec<_> = p.clips.iter().filter(|c| c.path != path).filter_map(known).collect();
        p.change(|e, _| {
            (*e).clone_from(&Edit::none(&own));
            for (other, of) in &others {
                e.append_edited((&path, &own), other, of, None);
            }
        });
        p.mark = Some((own.length, own.length * 2.0));
        p.change(|e, _| {
            e.swap((&path, &own), (own.length, own.length * 2.0), false);
        });
    }
    let length = p.source().unwrap().length;
    if std::env::var_os("XIQ_ADDING").is_some() {
        p.adding = Some(Default::default());
        [2, 1].into_iter().for_each(|k| p.pick_added(k));
    }
    if p.tab == Tab::Picture {
        // XIQ_SHAPE: one of the shapes; XIQ_PICK: the part that is closer is picked.
        let shape = std::env::var("XIQ_SHAPE").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        p.change(|e, _| (e.frame.shape, e.frame.x) = (shape, 0.4));
        p.add_block(length * 0.25, Some(length * 0.45));
        p.add_block(length * 0.7, None);
        p.block = std::env::var_os("XIQ_PICK").map(|_| 0);
    }
    if p.tab == Tab::Sound && p.source().unwrap().tracks.len() > 2 {
        p.change(|e, of| {
            e.voices[1].put(Part { from: 1.0, to: 2.5, percent: 250, fade: 2 });
            e.voices[1].on = true;
            e.voices[2] = Voice { volume: 60, ..Voice::default() };
            e.voices[2].put(Part { from: of.length * 0.5, to: of.length, percent: 0, fade: 20 });
        });
        (p.part, p.lane) = (Some(Picked { track: 1, from: 1.0, to: 2.5 }), 1);
    }
    // XIQ_PLACE and XIQ_LOOK: numbers of `Place` and `Clips`.
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<usize>().ok());
    let mut panels = Panels { mirrored: std::env::var_os("XIQ_MIRRORED").is_some(), ..Default::default() };
    panels.spots[Which::Xlip as usize] = Place::ALL[number("XIQ_PLACE").unwrap_or(2)].into();
    p.look = Clips::ALL[number("XIQ_LOOK").unwrap_or(0)];
    let shape = Shape::on((1600, 1000), &panels, p.tab);
    p.grid = (shape.content.w, shape.content.h);
    p.show_selected(true);
    // XIQ_SPAN=from-to: what of the clip the timeline shows, in seconds.
    if let Some((a, b)) = std::env::var("XIQ_SPAN").ok().and_then(|v| v.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))) {
        p.roll.put(Span(a, b), length);
    }
    let (w, size) = (app.xlip.worker.as_ref().unwrap(), (shape.strip.w, shape.strip.h));
    p.renew(Some(w));
    let seen = p.seen_of(p.roll.to(length), size.0);
    while (p.heard.waits() || !p.reels.whole(&seen, size.1)) && start.elapsed() < Duration::from_secs(20) {
        if let Some((path, length, batch)) = p.reels.due(&seen, size.1) {
            let turn = w.film(crate::services::xlip::film::Stills { path: path.clone(), apart: reel::apart(batch.level, length), first: batch.first, count: batch.count });
            p.reels.asked(path, turn, batch);
        }
        std::thread::sleep(Duration::from_millis(5));
        for done in w.take() {
            match done {
                Done::Still { turn, n, px } => p.reels.put(turn, n, px, &seen),
                Done::Stills { turn } => p.reels.over(turn),
                Done::Waves { path, waves } => p.heard.put(path, waves),
                _ => {}
            }
        }
    }
    p.renew(None);
    if p.tab == Tab::Text {
        // XIQ_WRITE: what is written, in one look after the other.
        let size = p.frame_size;
        p.fit_frames(&shape, sc);
        let black = |(w, h): (u32, u32)| Arc::new((0..w * h).map(|k| 0xFF20_3040 + (k % w / 4)).collect::<Vec<u32>>());
        p.frame = (size.0 > 0).then(|| (black(p.frame_size), p.frame_size));
        for (k, words) in std::env::var("XIQ_WRITE").unwrap_or("Wait for it...|WHAT A SHOT|two in one|yes".into()).split('|').enumerate() {
            p.add_block(length * 0.28, Some(length * (0.4 + 0.1 * k as f64)));
            p.change_text(|t| (t.text, t.look, t.colour, t.size, t.y) = (words.into(), k as u8 % 4, k as u8, 10, 0.15 + 0.23 * k as f64));
        }
        p.writing = Some(false);
        p.write_on();
    }
    // XIQ_SONGS: files that are put one after the other, or `choose`.
    let songs = std::env::var("XIQ_SONGS").unwrap_or_default();
    if songs == "choose" {
        app.choose_song(2.0);
        let names = ["Night Drive", "Sunrise over the very long and winding road (extended mix)", "Untitled 3"];
        let all = (0..40).map(|k| crate::services::xlip::song::File { path: format!("/{k}").into(), name: names[k % 3].into(), folder: ["Music", "Downloads"][k % 2].into(), saved: 0 });
        app.xlip.panel.as_mut().unwrap().songs_found(all.collect());
    } else if !songs.is_empty() {
        let p = app.xlip.panel.as_mut().unwrap();
        for song in songs.split(':') {
            let long = crate::services::xlip::song::length(Path::new(song)).unwrap();
            p.change(|e, of| {
                e.add_song(Path::new(song), long, length * 0.2, of);
            });
        }
        p.block = Some(0);
        p.renew(app.xlip.worker.as_ref());
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) && app.xlip.panel.as_ref().is_some_and(|p| p.heard.waits()) {
            app.on_xlip_readable();
            std::thread::sleep(Duration::from_millis(20));
        }
    }
    let p = app.xlip.panel.as_mut().unwrap();
    if let Some(down) = std::env::var("XIQ_DOWN").ok().and_then(|v| v.parse().ok()) {
        p.pos.set(down);
    }
    let (content, _) = layout(p, Rules { days: Some(14), gigabytes: None }, Some(&recorder()), shape, None, &fonts, wallpaper::unix_now());
    let stand = crate::app::stand::Stand::new(panels.spot(Which::Xlip), shape.w, shape.h);
    let ((lw, lh), body) = (stand.surface(), stand.body());
    let mut items = vec![stand.shape(shape.h, 1.0)];
    items.extend(content);
    crate::ui::scene::translate_items(&mut items[1..], body.x, body.y);
    let (w, h) = (crate::app::up(lw, sc), crate::app::up(lh, sc));
    let mut fb = crate::ui::render::fb::Framebuf::new(w, h);
    fb.view().fill(0xFF_44_50_60);
    crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view().with_scale(sc).clipped(Rect::new(0, 0, lw, lh)));
    let mut out = format!("P6 {w} {h} 255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            let p = fb.pixel(x, y);
            out.extend([(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
    }
    std::fs::write(to, out).unwrap();
}

/// An app with a clip open that `tracks` programs are heard in, its lanes shown.
fn mixing(tracks: usize) -> (AppState, Source) {
    let names = ["Overwatch", "Discord", "Spotify", "A browser with quite a long name", "Microphone", "mpv", "Steam", "Others"];
    let of = Source { tracks: names[..tracks].iter().map(|n| n.to_string()).collect(), plain: true, ..OF };
    let mut app = app(3);
    let p = app.xlip.panel.as_mut().unwrap();
    let path = p.path().unwrap().clone();
    let still = p.found[&path].as_ref().unwrap().1.clone();
    p.found.insert(path.clone(), Some((of.clone(), still)));
    p.heard.put(path, Arc::new(vec![vec![0.5; 600]; tracks]));
    app.xlip_act(Tab::Sound.act());
    (app, of)
}

pub(super) fn drawn(app: &AppState, sw: u32) -> Vec<Hit> {
    let shape = shape(sw, app.xlip.panel.as_ref().unwrap().tab);
    layout(app.xlip.panel.as_ref().unwrap(), Rules::default(), Some(&recorder()), shape, None, &fonts(), 0).1
}

pub(super) fn hit(app: &AppState, act: Act) -> Hit {
    drawn(app, 1600).into_iter().find(|h| h.target == Target::Clip(act)).unwrap_or_else(|| panic!("no {act:?}"))
}

/// Presses at a second on what `act` is on, and lets go at another.
pub(super) fn pull(app: &mut AppState, act: Act, from: f64, to: f64) {
    drag(app, act, from / OF.length, to / OF.length);
}

#[test]
fn every_track_has_a_lane_that_can_be_reached_and_is_inside() {
    for sw in [1280, 1600, 2560] {
        for tracks in [1, 3, 8] {
            let (app, _) = mixing(tracks);
            let hits = drawn(&app, sw);
            let shape = shape(sw, Tab::Sound);
            for k in 0..tracks as u8 {
                let mut before = Vec::new();
                for act in [Act::Voice(k), Act::Volume(k), Act::Level(k), Act::Lane(k)] {
                    let h = hits.iter().find(|h| h.target == Target::Clip(act)).unwrap();
                    assert!(h.area.h >= 14 && h.area.right() <= shape.w && h.area.bottom() <= shape.h - PAD, "{sw} {tracks}: {h:?}");
                    assert!(before.iter().all(|b: &Rect| Rect::intersect(*b, h.area).w == 0), "{act:?}");
                    before.push(h.area);
                }
            }
        }
    }
}

#[test]
fn a_track_is_switched_and_made_louder_and_as_it_was() {
    let (mut app, of) = mixing(3);
    let voices = |app: &AppState| app.xlip.panel.as_ref().unwrap().edit(&of).voices;
    assert_eq!(voices(&app).iter().map(|v| v.on).collect::<Vec<_>>(), [true, false, false]);
    app.xlip_act(Act::Voice(2));
    assert!(voices(&app)[2].on && !voices(&app)[1].on);
    let slider = hit(&app, Act::Volume(2));
    let y = slider.area.y as f64 + 3.0;
    app.xlip_press(slider, slider.track.right() as f64, y);
    assert_eq!(voices(&app)[2].volume, 200);
    assert!(app.xlip_motion(slider.track.x as f64 - 50.0, y));
    assert_eq!(voices(&app)[2].volume, 0);
    // Near the middle it is as it was recorded.
    app.xlip_motion(slider.track.x as f64 + slider.track.w as f64 * 0.52, y);
    assert_eq!(voices(&app)[2].volume, 100);
    app.xlip_motion(slider.track.right() as f64, y);
    assert!(app.xlip_release());
    app.xlip_act(Act::Level(2));
    assert_eq!(voices(&app)[2].volume, 100);
    app.xlip_act(Act::Quick(1));
    assert!(voices(&app).iter().all(|v| v.on));
}

/// Drags over the lane of `k`, between those shares of it.
fn pick(app: &mut AppState, k: u8, from: f64, to: f64) {
    let lane = hit(app, Act::Lane(k));
    let (x, y) = (|share: f64| lane.track.x as f64 + lane.track.w as f64 * share, lane.area.y as f64 + 3.0);
    app.xlip_press(lane, x(from), y);
    app.xlip_motion(x((from + to) / 2.0), y);
    app.xlip_motion(x(to), y);
    app.xlip_release();
}

fn voices(app: &AppState, of: &Source) -> Vec<Voice> {
    app.xlip.panel.as_ref().unwrap().edit(of).voices
}

#[test]
fn a_part_of_one_lane_is_muted_changed_and_put_back() {
    let (mut app, of) = mixing(3);
    // A click where nothing is picks nothing.
    pick(&mut app, 1, 0.25, 0.25);
    assert_eq!(app.xlip.panel.as_ref().unwrap().part, None);
    pick(&mut app, 1, 0.25, 0.5);
    app.xlip_act(Act::Mute);
    let part = |app: &AppState| voices(app, &of)[1].parts.clone();
    assert!(matches!(part(&app)[..], [Part { from, to, percent: 0, fade: 5 }] if (from - 7.5).abs() < 0.1 && (to - 15.0).abs() < 0.1), "{:?}", part(&app));
    // It is picked again by a click, and faded and raised.
    app.xlip_key(Key::Escape);
    pick(&mut app, 1, 0.4, 0.4);
    app.xlip_act(Act::PartFade(true));
    app.xlip_act(Act::PartLevel(true));
    app.xlip_key(Key::Right);
    assert!(matches!(part(&app)[..], [Part { percent: 25, fade: 10, .. }]), "{:?}", part(&app));
    app.xlip_key(Key::Delete);
    assert!(part(&app).is_empty() && app.xlip.panel.as_ref().unwrap().ask.is_none());
    // Escape lets go of the part, then of the lanes, then of xlip.
    app.xlip_key(Key::Escape);
    app.xlip_key(Key::Escape);
    assert!(app.xlip.is_open() && app.xlip.panel.as_ref().unwrap().tab == Tab::Clips);
}

#[test]
fn a_part_dragged_to_the_clip_s_end_reaches_it() {
    let (mut app, of) = mixing(2);
    pick(&mut app, 0, 0.8, 0.999);
    app.xlip_act(Act::Mute);
    assert_eq!(voices(&app, &of)[0].parts[0].to, of.length);
}

#[test]
fn one_voice_is_raised_with_no_other_heard_beside_it() {
    let (mut app, of) = mixing(3);
    pick(&mut app, 1, 0.5, 0.6);
    for _ in 0..4 {
        app.xlip_act(Act::PartLevel(true));
    }
    app.xlip_act(Act::Alone);
    let gains = |t: f64| voices(&app, &of).iter().map(|v| v.gain(t, of.length)).collect::<Vec<_>>();
    // It was off as a whole; what is wanted of it turns it on.
    assert_eq!(gains(16.5), [0.0, 2.5, 0.0]);
    assert_eq!(gains(5.0), [1.0, 1.0, 0.0]);
    app.xlip_act(Act::Alone);
    assert!(voices(&app, &of)[0].parts.is_empty() && voices(&app, &of)[1].parts.len() == 1);
}

#[test]
fn a_part_s_edge_is_pulled_over_another_and_back() {
    let (mut app, of) = mixing(2);
    pick(&mut app, 0, 0.6, 0.8);
    app.xlip_act(Act::PartLevel(false));
    pick(&mut app, 0, 0.2, 0.4);
    app.xlip_act(Act::Mute);
    let before = voices(&app, &of)[0].clone();
    let edge = hit(&app, Act::PartEnd);
    let (x, y) = (|share: f64| edge.track.x as f64 + edge.track.w as f64 * share, edge.area.y as f64 + 3.0);
    app.xlip_press(edge, x(0.4), y);
    app.xlip_motion(x(0.9), y);
    assert_eq!(voices(&app, &of)[0].parts.len(), 1);
    app.xlip_motion(x(0.5), y);
    app.xlip_release();
    let now = voices(&app, &of)[0].clone();
    assert!((now.parts[0].to - 15.0).abs() < 0.1 && now.parts[1] == before.parts[1], "{now:?}");
}

#[test]
fn a_clip_without_sound_is_shared_as_it_is_and_one_with_more_is_not_shared_as_it_is() {
    let silent = app(1);
    assert!(silent.xlip.shared().is_some());
    let (app, _) = mixing(2);
    assert_eq!(app.xlip.shared(), None);
}

#[test]
fn the_lanes_are_mixed_with_the_keys_alone() {
    let (mut app, of) = mixing(3);
    let press = |app: &mut AppState, keys: &[Key]| keys.iter().for_each(|k| app.xlip_key(k.clone()));
    press(&mut app, &[Key::Down, Key::Down, Key::Down, Key::Text("m".into()), Key::Left, Key::Left, Key::Up, Key::Right]);
    let voices = app.xlip.panel.as_ref().unwrap().edit(&of).voices;
    let as_set: Vec<_> = voices.iter().map(|v| (v.on, v.volume)).collect();
    assert_eq!(as_set, [(true, 100), (false, 105), (true, 90)]);
    // No further than as loud as it goes, and nothing.
    press(&mut app, &vec![Key::Right; 40]);
    assert_eq!(app.xlip.panel.as_ref().unwrap().edit(&of).voices[1].volume, 200);
    press(&mut app, &vec![Key::Left; 50]);
    assert_eq!(app.xlip.panel.as_ref().unwrap().edit(&of).voices[1].volume, 0);
    // Without the lanes they are for the clips again.
    press(&mut app, &[Key::Escape, Key::Right]);
    assert_eq!(app.xlip.panel.as_ref().unwrap().sel, 1);
}

#[test]
fn closer_a_part_is_picked_to_the_picture_and_what_is_out_of_sight_is_not_in_the_way() {
    let mut app = app(1);
    app.xlip.panel.as_mut().unwrap().at = 10.0;
    for _ in 0..12 {
        app.xlip_key(Key::Text("+".into()));
    }
    let p = app.xlip.panel.as_ref().unwrap();
    assert!((p.roll.to(OF.length).length() - 0.25).abs() < 0.01 && p.roll.moves());
    settle(&mut app);
    app.xlip_act(Tab::Edit.act());
    let hits = drawn(&app, 1600);
    let has = |a| hits.iter().any(|h| h.target == Target::Clip(a));
    assert!(has(Act::Strip) && !has(Act::Start) && !has(Act::End));
    // Twenty pixels are not two thirds of a second now but five thousandths.
    let strip = hit(&app, Act::Strip);
    app.xlip_press(strip, strip.track.x as f64 + 400.0, 5.0);
    app.xlip_motion(strip.track.x as f64 + 420.0, 5.0);
    app.xlip_release();
    let (a, b) = app.xlip.panel.as_ref().unwrap().mark.unwrap();
    assert!((b - a - 0.005).abs() < 0.001, "{a} {b}");
    for _ in 0..12 {
        app.xlip_key(Key::Text("-".into()));
    }
    assert!(app.xlip.panel.as_ref().unwrap().roll.is_all());
}

/// Lets the timeline get where it is going.
fn settle(app: &mut AppState) {
    while app.xlip.panel.as_mut().unwrap().step_roll(1.0 / 60.0) {}
}

#[test]
fn a_mark_pulled_past_the_edge_brings_more_of_the_clip() {
    let mut app = app(1);
    let p = app.xlip.panel.as_mut().unwrap();
    p.at = 5.0;
    p.zoom(5.0, 8.0);
    settle(&mut app);
    let before = app.xlip.panel.as_ref().unwrap().shown(&OF);
    app.xlip_act(Tab::Edit.act());
    let strip = hit(&app, Act::Strip);
    let right = strip.track.right() as f64;
    app.xlip_press(strip, right - 50.0, 5.0);
    app.xlip_motion(right + 40.0, 5.0);
    // Held there, it goes on by itself, and no longer than there is more.
    for _ in 0..30 {
        app.step_xlip(1.0 / 60.0);
    }
    let p = app.xlip.panel.as_ref().unwrap();
    let (now, mark) = (p.shown(&OF), p.mark.unwrap());
    let gone = (now.0 - before.0) / now.length();
    assert!((gone - 0.35).abs() < 0.01 && (mark.1 - now.1).abs() < 0.01, "{gone} {now:?} {mark:?}");
    assert!(app.xlip_active());
    for _ in 0..2000 {
        app.step_xlip(1.0 / 60.0);
    }
    let p = app.xlip.panel.as_ref().unwrap();
    assert!(p.pull.is_none() && (p.mark.unwrap().1 - OF.length).abs() < 1e-6);
}

#[test]
fn a_picture_at_a_time_with_the_keys() {
    let mut app = app(1);
    app.xlip.panel.as_mut().unwrap().at = 1.0;
    for key in [".", ".", ".", ","] {
        app.xlip_key(Key::Text(key.into()));
    }
    let at = app.xlip.panel.as_ref().unwrap().at;
    assert!((at - 1.0 - 2.0 / 60.0).abs() < 1e-9, "{at}");
}

#[test]
fn a_part_picked_is_slowed_alone_and_picked_again_by_a_click() {
    let mut app = app(1);
    app.xlip_act(Tab::Edit.act());
    let strip = hit(&app, Act::Strip);
    let x = |share: f64| strip.track.x as f64 + strip.track.w as f64 * share;
    let drag = |app: &mut AppState, from: f64, to: f64| {
        app.xlip_press(strip, x(from), 5.0);
        app.xlip_motion(x(to), 5.0);
        app.xlip_release();
    };
    drag(&mut app, 0.5, 0.6);
    app.xlip_act(Act::Speed(1));
    assert!((edit_of(&app).length() - 33.0).abs() < 0.1 && edit_of(&app).speed == 1.0);
    // A click picks the part that is there.
    drag(&mut app, 0.2, 0.2);
    assert_eq!(app.xlip.panel.as_ref().unwrap().mark, Some((0.0, 15.0)));
    drag(&mut app, 0.55, 0.55);
    app.xlip_act(Act::KeepOnly);
    let edit = edit_of(&app);
    assert!((edit.start - 15.0).abs() < 0.1 && (edit.end - 18.0).abs() < 0.1 && (edit.length() - 6.0).abs() < 0.1, "{edit:?}");
}

#[test]
fn a_cut_is_picked_and_its_sides_fade_into_each_other() {
    let mut app = app(1);
    app.xlip_act(Tab::Edit.act());
    let strip = hit(&app, Act::Strip);
    let x = |share: f64| strip.track.x as f64 + strip.track.w as f64 * share;
    app.xlip_press(strip, x(0.5), 5.0);
    app.xlip_motion(x(0.6), 5.0);
    app.xlip_release();
    app.xlip_act(Act::CutOut);
    let straight = edit_of(&app).length();
    // It is picked as it is made.
    let ways = hit(&app, Act::Way(1));
    app.xlip_press(ways, 1.0, 1.0);
    app.xlip_act(Act::Takes(true));
    assert!((straight - edit_of(&app).length() - 0.8).abs() < 1e-6);
    app.xlip_key(Key::Escape);
    assert!(app.xlip.is_open() && !drawn(&app, 1600).iter().any(|h| h.target == Target::Clip(Act::Way(1))));
    let cut = hit(&app, Act::PickCut(0));
    app.xlip_press(cut, cut.area.x as f64 + 5.0, 5.0);
    let back = hit(&app, Act::PutBack(0));
    app.xlip_press(back, 1.0, 1.0);
    assert_eq!(edit_of(&app), Edit::none(&OF));
}

#[test]
fn a_track_comes_in_and_goes_out_over_the_part_picked() {
    let (mut app, of) = mixing(3);
    pick(&mut app, 2, 0.2, 0.3);
    app.xlip_act(Act::FadeIn);
    pick(&mut app, 2, 0.8, 0.9);
    app.xlip_act(Act::FadeOut);
    let gain = |t: f64| (voices(&app, &of)[2].gain(t, of.length) * 10.0).round();
    assert_eq!([0.0, 5.9, 7.5, 9.1, 20.0, 25.5, 27.1, 29.9].map(gain), [0.0, 0.0, 5.0, 10.0, 10.0, 5.0, 0.0, 0.0]);
}

/// Presses at one share of what `act` is on and lets go at another.
pub(super) fn drag(app: &mut AppState, act: Act, from: f64, to: f64) {
    let h = hit(app, act);
    let (x, y) = (|share: f64| h.track.x as f64 + h.track.w as f64 * share, h.area.y as f64 + 2.0);
    app.xlip_press(h, x(from), y);
    app.xlip_motion(x((from + to) / 2.0), y);
    app.xlip_motion(x(to), y);
    app.xlip_release();
}

#[test]
fn changes_are_taken_back_one_at_a_time_and_done_again() {
    let mut app = app(2);
    app.xlip_act(Tab::Edit.act());
    // A handle pulled is one change, however far it went.
    drag(&mut app, Act::Start, 0.0, 0.3);
    let trimmed = edit_of(&app);
    drag(&mut app, Act::Strip, 0.5, 0.6);
    app.xlip_key(Key::Text("x".into()));
    let cut = edit_of(&app);
    assert!(trimmed.start > 8.0 && cut.cuts.len() == 1);
    app.xlip_key(Key::Undo);
    assert_eq!(edit_of(&app), trimmed);
    app.xlip_key(Key::Undo);
    assert_eq!(edit_of(&app), Edit::none(&OF));
    // There is no more to take back.
    app.xlip_key(Key::Undo);
    assert_eq!(edit_of(&app), Edit::none(&OF));
    app.xlip_key(Key::Redo);
    app.xlip_key(Key::Redo);
    assert_eq!(edit_of(&app), cut);
    // Starting over is a change like another, and another clip has its own.
    let over = hit(&app, Act::Reset);
    app.xlip_press(over, 1.0, 1.0);
    app.xlip_key(Key::Undo);
    assert_eq!(edit_of(&app), cut);
    app.select_clip(1);
    app.xlip_key(Key::Undo);
    assert_eq!(edit_of(&app), Edit::none(&OF));
    app.select_clip(0);
    assert_eq!(edit_of(&app), cut);
    // Something new, and what was taken back is gone.
    app.xlip_key(Key::Undo);
    app.xlip_key(Key::Text("5".into()));
    assert!(!app.xlip.panel.as_ref().unwrap().can_undo(false));
}

#[test]
fn all_voices_changed_by_one_press_are_taken_back_by_one() {
    let (mut app, of) = mixing(3);
    let before = voices(&app, &of);
    let all = hit(&app, Act::Quick(1));
    app.xlip_press(all, 1.0, 1.0);
    assert!(voices(&app, &of).iter().all(|v| v.on));
    app.xlip_key(Key::Undo);
    assert_eq!(voices(&app, &of), before);
}

#[test]
fn an_edge_close_to_another_is_kept_to_and_one_further_off_is_not() {
    let mut app = app(1);
    app.xlip_act(Tab::Edit.act());
    app.xlip.panel.as_mut().unwrap().change(|e, _| {
        e.cut(15.0, 18.0);
    });
    // Seven of the strip's 1008 px are a fifth of a second.
    drag(&mut app, Act::Strip, 0.3, (15.0 - 0.15) / 30.0);
    let mark = app.xlip.panel.as_ref().unwrap().mark.unwrap();
    assert!(mark.1 == 15.0 && (mark.0 - 9.0).abs() < 1e-6, "{mark:?}");
    drag(&mut app, Act::Strip, 0.3, (15.0 - 0.4) / 30.0);
    let mark = app.xlip.panel.as_ref().unwrap().mark.unwrap();
    assert!((mark.1 - 14.6).abs() < 1e-6, "{mark:?}");
    // The picture looked at is one, and a handle does not keep to itself.
    app.xlip.panel.as_mut().unwrap().at = 6.0;
    drag(&mut app, Act::Start, 0.0, 6.1 / 30.0);
    assert_eq!(edit_of(&app).start, 6.0);
    drag(&mut app, Act::Start, 0.2, 6.4 / 30.0);
    assert!((edit_of(&app).start - 6.4).abs() < 1e-6);
    assert_eq!(app.xlip.panel.as_ref().unwrap().snap, None);
}

#[test]
fn the_ruler_goes_somewhere_and_picks_nothing() {
    let mut app = app(1);
    app.xlip_act(Tab::Edit.act());
    drag(&mut app, Act::Strip, 0.2, 0.4);
    let mark = app.xlip.panel.as_ref().unwrap().mark;
    drag(&mut app, Act::Ruler, 0.6, 0.8);
    let p = app.xlip.panel.as_ref().unwrap();
    assert!((p.at - 24.0).abs() < 1e-6 && p.mark == mark && mark.is_some());
}

#[test]
fn a_part_s_corner_sets_how_long_it_fades() {
    let (mut app, of) = mixing(2);
    pick(&mut app, 0, 0.2, 0.6);
    // What is as loud as the rest has nothing to fade to.
    assert!(!drawn(&app, 1600).iter().any(|h| h.target == Target::Clip(Act::Corner(true))));
    app.xlip_act(Act::Mute);
    drag(&mut app, Act::Corner(true), 0.22, 0.3);
    let part = voices(&app, &of)[0].parts[0];
    assert!(part.fade == 30 && (part.from - 6.0).abs() < 1e-6, "{part:?}");
    drag(&mut app, Act::Corner(false), 0.5, 0.55);
    assert_eq!(voices(&app, &of)[0].parts[0].fade, 15);
    // No longer than the part, nor less than at once.
    drag(&mut app, Act::Corner(false), 0.55, 0.9);
    assert_eq!(voices(&app, &of)[0].parts[0].fade, 0);
    drag(&mut app, Act::Corner(true), 0.22, 0.95);
    assert_eq!(voices(&app, &of)[0].parts[0].fade, 120);
}

#[test]
fn a_part_of_the_clip_is_silenced_whole_and_heard_again() {
    let (mut app, of) = mixing(3);
    app.xlip_act(Tab::Edit.act());
    drag(&mut app, Act::Strip, 0.5, 0.6);
    app.xlip_act(Act::Hush);
    assert!(voices(&app, &of).iter().all(|v| v.level(16.5, of.length) == 0.0 && v.level(5.0, of.length) == 1.0));
    app.xlip_act(Act::Hush);
    assert!(voices(&app, &of).iter().all(|v| v.parts.is_empty()));
}

#[test]
fn a_clip_is_opened_to_edit_by_two_clicks_and_the_gear_closes_what_it_opened() {
    let mut app = app(5);
    let tab = |app: &AppState| app.xlip.panel.as_ref().unwrap().tab;
    let click = |app: &mut AppState, i: u16| {
        let card = hit(app, Act::Card(i));
        app.xlip_press(card, card.area.x as f64 + 9.0, card.area.y as f64 + 9.0);
        app.xlip_release();
    };
    click(&mut app, 3);
    click(&mut app, 1);
    assert!(app.xlip.panel.as_ref().unwrap().sel == 1 && tab(&app) == Tab::Clips);
    click(&mut app, 1);
    assert_eq!(tab(&app), Tab::Edit);
    app.xlip_act(Tab::Recorder.act());
    assert_eq!(tab(&app), Tab::Recorder);
    app.xlip_act(Tab::Recorder.act());
    assert_eq!(tab(&app), Tab::Clips);
}

#[test]
fn the_selected_clip_is_always_in_sight() {
    let mut app = app(60);
    for (key, n) in [(Key::Down, 12), (Key::Up, 5), (Key::End, 1), (Key::Up, 3), (Key::Home, 1)] {
        for _ in 0..n {
            app.xlip_key(key.clone());
        }
        let p = app.xlip.panel.as_mut().unwrap();
        p.pos.set(p.pos.target());
        let sel = p.sel as u16;
        let card = hit(&app, Act::Card(sel));
        assert_eq!(card.area.h, 130, "{key:?} {sel}");
    }
}

#[test]
fn a_new_favourite_goes_to_the_top_and_stays_open() {
    let mut p = panel(5);
    p.sel = 3;
    let open = p.path().cloned();
    p.clips[3].starred = true;
    gallery::arrange(&mut p.clips);
    assert_eq!(Some(&p.clips[0].path), open.as_ref());
    assert_eq!(p.newest(), (0..5).max_by_key(|&i| p.clips[i].path.clone()).unwrap());
}

#[test]
fn the_pointer_on_a_clip_is_heard_of_and_on_the_open_one_plays_nothing() {
    let mut app = app(3);
    let mut over = |i: u16| {
        app.set_drop_hover_target(Some(Target::Clip(Act::Card(i))));
        let clip = app.xlip.panel.as_ref().unwrap().glance.as_ref().map(|g| g.clip);
        (clip, app.xlip_active())
    };
    assert_eq!([over(1), over(2), over(0)], [(Some(1), true), (Some(2), true), (None, false)]);
}

#[test]
fn a_key_chosen_for_clips_switches_them_on_and_says_so() {
    let mut rec = Recorder { on: false, ..recorder() };
    assert_eq!(key_taken(false, "F6", &rec), (true, "F6 saves a clip. Clips are switched on now".to_string()));
    assert!(!key_taken(true, "F6", &rec).0, "the other key has nothing to do with it");
    rec.on = true;
    assert_eq!(key_taken(false, "F6", &rec), (false, "F6 saves a clip".to_string()));
}

#[test]
fn the_exact_size_goes_up_to_the_clip_s_own_and_down_to_one() {
    let down: Vec<_> = std::iter::successors(share::sized(None, 112, false), |&m| share::sized(Some(m), 112, false).filter(|&n| n < m)).collect();
    assert_eq!(down[..4], [100, 95, 90, 85]);
    assert_eq!(down[down.len() - 11..], [15, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1]);
    assert_eq!(share::sized(Some(37), 112, true), Some(40));
    assert_eq!(share::sized(Some(37), 112, false), Some(35));
    assert_eq!(share::sized(Some(100), 112, true), None, "past its own it is at its best");
    assert_eq!(share::sized(None, 112, true), None);
}

#[test]
fn what_a_copy_comes_to_is_written_clear_of_the_button() {
    let fonts = fonts();
    let mut p = panel(1);
    p.note = "Copied".into();
    for sw in [1024, 1280, 1600] {
        for tab in TABS.into_iter().filter(|t| *t != Tab::Recorder) {
            p.tab = tab;
            let shape = shape(sw, tab);
            let (items, _) = layout(&p, Rules::default(), None, shape, None, &fonts, 0);
            let at = |what: &str| {
                let place = |i: &crate::ui::scene::Item| match i {
                    crate::ui::scene::Item::Text { text, rect, .. } if text.contains(what) => Some(*rect),
                    _ => None,
                };
                items.iter().find_map(place).unwrap()
            };
            assert!(at("about ").bottom() <= at("Copied").y, "{sw} {tab:?}: {:?} {:?}", at("about "), at("Copied"));
        }
    }
}

#[test]
fn the_size_is_pressed_and_typed_and_enter_only_ends_that() {
    let mut app = app(1);
    app.xlip_act(Tab::Edit.act());
    app.xlip_act(Act::TypeSize);
    let typing = |app: &AppState| app.xlip.panel.as_ref().unwrap().typing;
    assert!(typing(&app));
    for key in ["3", "x", "7"] {
        app.xlip_key(Key::Text(key.into()));
    }
    app.xlip_key(Key::Enter);
    assert!(!typing(&app) && app.xlip.is_open() && app.xlip.making.is_none());
    assert_eq!(edit_of(&app).quality, Quality::Megabytes(37));
    // Another press starts anew.
    app.xlip_act(Act::TypeSize);
    app.xlip_key(Key::Text("8".into()));
    app.xlip_act(Act::Exact(false));
    assert!(!typing(&app));
    assert_eq!(edit_of(&app).quality, Quality::Megabytes(7));
}
