use std::sync::Arc;

use super::view::{date_at, fit, layout, title, PAD};
use super::*;
use crate::app::stand::{Clips, Panels, Place, Which};
use crate::config::Look;
use crate::services::xlip::edit::Cut;
use crate::services::xlip::join::Way;
use crate::services::xlip::sound::Sound;

pub(super) const OF: Source = Source { length: 30.0, w: 2560, h: 1600, tracks: Vec::new(), all: false, mixed: false, plain: false, rate: 60, bytes: 225_000_000 };

/// As it is in the middle of a screen so wide.
fn shape(sw: u32, tab: Tab) -> Shape {
    Shape::on((sw, 1200), &Panels::default(), tab, 1)
}

pub(super) fn fonts() -> FontSet {
    let load = |l: &[&str]| l.iter().find_map(|p| crate::ui::render::font::Painter::new(p).ok()).unwrap();
    FontSet::new(load(&N::MONO_FONTS), load(&N::SANS_FONTS))
}

fn panel(n: usize) -> Panel {
    let mut p = Panel::new(0, "/c".into(), Works::default());
    p.ext = Tween::new(1.0, 0.1);
    p.ready = true;
    let still = crate::services::xlip::Look::Still(Arc::new(vec![0xFF33_6699; (STILL.0 * STILL.1) as usize]));
    for i in 0..n {
        let path = PathBuf::from(format!("/c/Overwatch 2026-12-24 09-05-{i:02}.mp4"));
        p.clips.push(Kept { path: path.clone(), saved: 1_000_000, bytes: OF.bytes, ..Kept::default() });
        p.found.insert(path, Some((OF, still.clone())));
    }
    p
}

/// One more, that is ten seconds of sound alone.
pub(super) fn recorded_sound(p: &mut Panel) {
    let path = PathBuf::from("/m/Recordings/Sound 2026-12-24 08-00-00.wav");
    let of = Source { length: 10.0, tracks: vec!["Sound".into()], plain: true, rate: 60, bytes: 1_920_000, ..Source::default() };
    p.clips.push(Kept { path: path.clone(), saved: 999_999, bytes: of.bytes, sound: true, ..Kept::default() });
    p.found.insert(path, Some((of, crate::services::xlip::Look::Wave((0..96).map(|k| (k % 12) as f32 / 12.0).collect()))));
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
    Recorder { on: true, key: "Mod+Shift+P".into(), record: Some("Mod+Shift+R".into()), recording: false, seconds: "30".into(), megabits: "60".into(), rate: Some("60".into()), sound: "all".into(), microphone: false, alone: Some(Alone { on: false, key: "Mod+Shift+A".into(), microphone: false }) }
}

/// Something of everything that can be on the timeline.
fn full(p: &mut Panel, tracks: usize) {
    let names = ["Overwatch", "Discord", "Spotify", "A browser with quite a long name", "Microphone", "mpv", "Steam", "Others"];
    p.found.values_mut().flatten().for_each(|f| f.0.tracks = names[..tracks].iter().map(|n| n.to_string()).collect());
    p.change(|e, of| {
        e.cut(20.0, 21.0);
        e.split(9.0);
        e.cuts[0].way = Way::Fade;
        e.pace(12.0, 14.0, 0.5);
        e.zooms.push(Zoom { from: 2.0, to: 6.0, ..Zoom::default() });
        e.texts.push(Text { from: 1.0, to: 5.0, ..Text::default() });
        e.texts.push(Text { from: 4.0, to: 8.0, ..Text::default() });
        e.add_song(Path::new("/m/Night Drive.mp3"), 200.0, 3.0, of);
        e.voices.iter_mut().take(1).for_each(|v| v.put(Part { from: 3.0, to: 6.0, percent: 0, fade: 5 }));
    });
}

/// All that can be picked of that, and what the column then has.
fn picks() -> Vec<(Pick, Vec<Act>)> {
    vec![
        (Pick::Nothing, vec![Act::Speed(6), Act::Opens(true), Act::Closes(false), Act::Quick(1), Act::Crop, Act::Board]),
        (Pick::Part(3.0, 5.0), vec![Act::CutOut, Act::KeepOnly, Act::Hush, Act::Speed(0), Act::Twice, Act::Board]),
        (Pick::Part(21.0, 30.0), vec![Act::CutOut, Act::Swap(false)]),
        (Pick::Parts(Many::of([0, 1])), vec![Act::CutOut, Act::KeepOnly, Act::Hush, Act::Speed(0), Act::Way(1), Act::Takes(true), Act::Board]),
        (Pick::Cut(0), vec![Act::Way(1), Act::Takes(true), Act::PutBack(0)]),
        (Pick::Cut(1), vec![Act::Way(4), Act::Takes(false), Act::PutBack(1)]),
        (Pick::Frame, vec![Act::Shape(2), Act::FrameBy(true), Act::Frame, Act::Crop]),
        (Pick::Block(Sort::Zooms, 0), vec![Act::FrameBy(false), Act::Ease(true), Act::BlockGone, Act::Frame, Act::FrameCorner(3)]),
        (Pick::Block(Sort::Texts, 1), vec![Act::Write, Act::TextSize(true), Act::TextLook(3), Act::TextColour(6), Act::TextFade(true), Act::BlockGone]),
        (Pick::Block(Sort::Songs, 0), vec![Act::SongLevel(true), Act::SongSkip(true), Act::SongFade(false), Act::BlockGone, Act::Board]),
        (Pick::Sound(Picked { track: 0, from: 3.0, to: 6.0 }), vec![Act::Mute, Act::Alone, Act::PartLevel(true), Act::PartFade(true), Act::FadeIn, Act::FadeOut, Act::PartStart, Act::Corner(true), Act::Board]),
        (Pick::Track(1), vec![Act::Voice(1), Act::Louder(1, true), Act::Louder(1, false), Act::Board]),
    ]
}

/// Nothing sticks out of the body, and there is room to press each thing: of
/// two at one place it is the first that is meant.
pub(super) fn reached(shape: &Shape, hits: &[Hit], at: &str) {
    for (k, h) in hits.iter().enumerate() {
        let a = h.area;
        assert!(a.x + 8 >= PAD && a.right() <= shape.w - PAD + 8 && a.bottom() <= shape.h, "{at}: {h:?}");
        let on = |r: Rect, x: u32, y: u32| (r.x..r.right()).contains(&x) && (r.y..r.bottom()).contains(&y);
        let free = |x: u32, y: u32| !hits[..k].iter().any(|o| on(o.area, x, y));
        let points = (0..a.h).step_by(2).flat_map(|y| (0..a.w).step_by(2).map(move |x| (a.x + x, a.y + y)));
        let room = points.filter(|&(x, y)| free(x, y)).count() * 4;
        assert!(room >= 40, "{at}: {room} px of {h:?}");
    }
}

/// Those that are pressed on the strip are over each other, what matters most
/// first; none else is over another but what is on it.
pub(super) fn apart(hits: &[Hit], at: &str) {
    let strip = |h: &Hit| matches!(h.target, Target::Clip(Act::Strip | Act::Ruler | Act::Start | Act::End | Act::Piece(_) | Act::PickCut(_) | Act::CutEdge(..) | Act::Seam(_) | Act::Meet(_) | Act::MeetEnd(..) | Act::Opening(_)));
    for (i, a) in hits.iter().enumerate() {
        for b in &hits[i + 1..] {
            let both = Rect::intersect(a.area, b.area);
            let on = matches!(b.target, Target::Clip(Act::Frame | Act::Blocks(_) | Act::Block(..) | Act::Lane(_) | Act::Player | Act::Title(_)));
            assert!(both.w == 0 || both.h == 0 || (strip(a) && strip(b)) || on, "{at}: {a:?} {b:?}");
        }
    }
}

#[test]
fn everything_is_inside_and_can_be_reached() {
    let fonts = fonts();
    for sw in [1280, 1600, 2560] {
        for n in [0, 1, 40] {
            let mut p = panel(n);
            p.sel = n / 2;
            full(&mut p, 2);
            for tab in TABS {
                p.tab = tab;
                let shape = p.shape((sw, 1200), &Panels::default());
                p.grid = (shape.content.w, shape.content.h);
                p.show_selected(true);
                let (_, hits) = layout(&p, Rules::default(), Some(&recorder()), shape, None, &fonts, 1_000_000);
                let at = format!("{sw} {n} {tab:?}");
                reached(&shape, &hits, &at);
                apart(&hits, &at);
                let has = |a: Act| hits.iter().any(|h| h.target == Target::Clip(a));
                assert!(TABS.into_iter().all(|t| has(t.act())), "{at}");
                let only = |acts: &[Act], there: bool| acts.iter().for_each(|a| assert_eq!(has(*a), there, "{at} {a:?}"));
                only(&[Act::Record, Act::Key(Keyed::Clip), Act::Key(Keyed::Record), Act::Key(Keyed::Sound), Act::OnlySound, Act::OnlySoundVoice, Act::RecordNow, Act::Microphone, Act::Whose(2), Act::Days(true), Act::Gigabytes(false)], tab == Tab::Recorder);
                only(&[Act::Player, Act::Copy, Act::Make, Act::Rename], n > 0 && tab != Tab::Recorder);
                only(&[Act::Delete, Act::Size(1), Act::Size(3), Act::Exact(true), Act::TypeSize, Act::Height(1), Act::Rate(1), Act::Star, Act::Card(p.sel as u16)], n > 0 && tab == Tab::Clips);
                only(&[Act::Start, Act::End, Act::Ruler, Act::StartHere, Act::Step(true), Act::Zoom(true), Act::Split, Act::Share, Act::Undo], n > 0 && tab == Tab::Edit);
                // All that is on it, whatever it is, and a way to put more there.
                only(&[Act::AddClips, Act::AddText, Act::AddZoom, Act::AddMusic, Act::Voice(1), Act::Volume(1), Act::Track(0), Act::Lane(1)], n > 0 && tab == Tab::Edit);
                only(&[Act::Piece(0), Act::Piece(2), Act::PickCut(1), Act::CutEdge(1, true), Act::Seam(0), Act::Meet(0), Act::MeetEnd(0, true), Act::Opening(true)], n > 0 && tab == Tab::Edit);
                only(&[Act::Blocks(Sort::Zooms), Act::Block(Sort::Texts, 1), Act::BlockEnd(Sort::Songs, 0, true), Act::Block(Sort::Zooms, 0)], n > 0 && tab == Tab::Edit);
            }
        }
    }
}

/// Wherever it stands, either way round, however the clips are shown and
/// whatever is picked of one.
#[test]
fn it_fits_every_place_and_its_mirror_image() {
    let fonts = fonts();
    let mut p = panel(40);
    full(&mut p, 2);
    for (place, mirrored, screen) in Place::ALL.into_iter().flat_map(|p| [(p, false, (1920, 1080)), (p, true, (1366, 768)), (p, true, (2560, 1440))]) {
        let mut panels = Panels { mirrored, ..Default::default() };
        panels.spots[Which::Xlip as usize] = place.into();
        for &look in Clips::ALL.iter() {
            let at = format!("{place:?} {screen:?} {mirrored} {look:?}");
            (p.tab, p.look) = (Tab::Clips, look);
            let shape = p.shape(screen, &panels);
            assert!(shape.w <= screen.0 && shape.h <= screen.1, "{at}: {} by {}", shape.w, shape.h);
            p.grid = (shape.content.w, shape.content.h);
            p.show_selected(true);
            let (_, hits) = layout(&p, Rules::default(), Some(&recorder()), shape, None, &fonts, 1_000_000);
            reached(&shape, &hits, &at);
            apart(&hits, &at);
            let clip = hits.iter().find(|h| h.target == Target::Clip(Act::Card(p.sel as u16))).unwrap();
            assert_eq!(clip.area.x > shape.player.x, mirrored, "{at}");
        }
        p.tab = Tab::Edit;
        for (tracks, (pick, acts)) in [0, 2, 8].into_iter().flat_map(|n| picks().into_iter().map(move |p| (n, p))) {
            p.found.values_mut().flatten().for_each(|f| f.0.tracks = (0..tracks).map(|k| format!("Program {k}")).collect());
            if matches!(pick, Pick::Sound(_) | Pick::Track(_)) && tracks == 0 {
                continue;
            }
            p.pick = pick;
            let at = format!("{place:?} {screen:?} {mirrored} {tracks} {pick:?}");
            let shape = p.shape(screen, &panels);
            assert!(shape.w <= screen.0 && shape.h <= screen.1, "{at}: {} by {}", shape.w, shape.h);
            let (_, hits) = layout(&p, Rules::default(), None, shape, None, &fonts, 1_000_000);
            reached(&shape, &hits, &at);
            apart(&hits, &at);
            let there = |a: &Act| tracks > 0 && a == &Act::Alone || tracks == 0 && matches!(a, Act::Quick(_) | Act::Hush) || hits.iter().any(|h| h.target == Target::Clip(*a));
            assert!(acts.iter().all(there), "{at}: {acts:?}");
            // What is set beside the player is not in the way of the copy.
            let copy = hits.iter().find(|h| h.target == Target::Clip(Act::Share)).unwrap().area;
            let beside = |h: &&Hit| h.area.x >= shape.column.x && h.area.right() <= shape.column.right() && h.area.y >= shape.column.y && h.area.bottom() <= shape.column.bottom();
            assert!(hits.iter().filter(beside).all(|h| h.area.bottom() <= copy.y || h.area.y >= copy.y), "{at}");
            assert_eq!(shape.column.x < shape.player.x, mirrored, "{at}");
        }
    }
}

/// However many tracks there are, the strip can be worked on and the player is
/// larger than anything else.
#[test]
fn the_player_has_most_of_the_room_and_no_lane_is_lost() {
    for (screen, tracks) in [(1366, 768), (1920, 1080), (2560, 1600)].into_iter().flat_map(|s| (0..=8).map(move |t| (s, t))) {
        let shape = Shape::on(screen, &Panels::default(), Tab::Edit, tracks);
        let at = format!("{screen:?} {tracks}: {shape:?}");
        assert!(shape.h == Shape::on(screen, &Panels::default(), Tab::Clips, 1).h, "{at}");
        let picture = shape.picture((2560, 1600));
        assert!(picture.w * picture.h > shape.column.w * shape.column.h && picture.h >= shape.h * 4 / 10, "{at}");
        assert!(shape.strip.h >= 44, "{at}");
        for rows in [[1, 1, 1], [3, 1, 3]] {
            let stack = shape.stack(rows, tracks);
            assert!(stack.step >= 9 && stack.blocks.iter().zip(rows).all(|(b, n)| b.h >= 9 * n), "{at} {stack:?}");
            assert!(stack.blocks.windows(2).all(|b| b[0].bottom() < b[1].y), "{at} {stack:?}");
            assert!(stack.blocks[0].y > shape.strip.bottom() && stack.tracks + stack.step * tracks.max(1) as u32 <= shape.roll.y, "{at} {stack:?}");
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
    (p.tab, p.sharing) = (Tab::Edit, true);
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
    assert_eq!(app.xlip.panel.as_ref().unwrap().mark(), Some((5.0, 15.0)));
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
    assert!(p.pick == Pick::Nothing && (p.at - 15.0).abs() < 0.3);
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
    app.xlip.panel.as_mut().unwrap().keying = Some(Keyed::Sound);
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
    app.xlip.panel = Some(Panel::new(0, dir.clone(), Works::default()));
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
    let names = [(67, "F9"), (68, "F10"), (88, "F12"), (183, "F13"), (25, "P"), (11, "0"), (50, "M"), (127, "Menu"), (79, "Num1"), (82, "Num0"), (98, "NumDivide")];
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
///
/// XIQ_TAB: 0 the clips, 1 the editor, 2 the settings. XIQ_PICK: `part`, `cut`,
/// `several`, `split`, `frame`, `zoom`, `text`, `song`, `sound`, `track`, `size`, `carry`.
/// XIQ_BARE: with nothing done to the clip; XIQ_JOIN: the others come after it.
/// XIQ_SPAN=from-to: what of it the timeline shows, in seconds. XIQ_SKIM: where
/// the pointer is, over what XIQ_OVER says (`text`, `zoom`, `music`, `meet`).
/// XIQ_KEYS: what the keys do.
/// XIQ_PLACES: say where all is that can be pressed, for `xic/scripts/xlip.py`.
#[test]
#[ignore]
fn xlip_preview() {
    let (Ok(to), Ok(dir)) = (std::env::var("XIQ_PREVIEW"), std::env::var("XIQ_CLIPS")) else { return };
    crate::config::accents::of_preview();
    let set = |name: &str| std::env::var(name).ok();
    let number = |name: &str| set(name).and_then(|v| v.parse::<usize>().ok());
    let fonts = fonts();
    let mut app = AppState::default();
    app.xlip.worker = Worker::spawn();
    let mut p = Panel::new(0, dir.into(), Works::default());
    p.list(&Default::default());
    app.xlip.worker.as_ref().unwrap().look(p.unseen());
    (p.ready, p.ext) = (true, Tween::new(1.0, 0.1));
    app.xlip.panel = Some(p);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) && app.xlip.panel.as_ref().is_some_and(|p| p.waves().is_none() || !p.seen()) {
        std::thread::sleep(Duration::from_millis(20));
        app.on_xlip_readable();
    }
    let sc = set("XIQ_SCALE").and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let p = app.xlip.panel.as_mut().unwrap();
    p.tab = TABS[number("XIQ_TAB").unwrap_or(0) % TABS.len()];
    p.clips.iter_mut().skip(1).step_by(6).for_each(|c| c.starred = true);
    gallery::arrange(&mut p.clips);
    p.sel = p.newest();
    if set("XIQ_JOIN").is_some() {
        let (path, own) = p.own().unwrap();
        let known = |c: &Kept| Some((c.path.clone(), p.found.get(&c.path)?.as_ref()?.0.clone()));
        let others: Vec<_> = p.clips.iter().filter(|c| c.path != path).filter_map(known).collect();
        p.begin_project(&others.iter().map(|o| o.0.clone()).collect::<Vec<_>>());
        p.change(|e, _| {
            for (other, of) in &others {
                e.append_edited((&path, &own), other, of, None);
            }
        });
        // One of the others was worked on by itself, too.
        let cut = Edit { end: 5.0, ..Edit::none(&others[0].1) };
        p.works.edits.insert(others[0].0.clone(), cut);
        let open = p.path().cloned();
        p.lay_out(open);
    }
    let length = p.source().unwrap().length;
    p.at = length * 0.3;
    if set("XIQ_BARE").is_none() && p.tab == Tab::Edit {
        edited(p, length);
    }
    if let Some(m) = set("XIQ_MB").and_then(|m| m.parse().ok()) {
        p.change(|e, _| e.quality = Quality::Megabytes(m));
    }
    if set("XIQ_TYPING").is_some() {
        (p.typing, p.typed) = (true, "3".into());
    }
    if set("XIQ_ADDING").is_some() {
        p.adding = Some(Default::default());
        [2, 1].into_iter().for_each(|k| p.pick_added(k));
    }
    for song in set("XIQ_SONGS").iter().flat_map(|s| s.split(':')).filter(|s| s.starts_with('/')) {
        let long = crate::services::xlip::song::length(Path::new(song)).unwrap();
        p.change(|e, of| {
            e.add_song(Path::new(song), long, length * 0.2, of);
        });
    }
    // XIQ_PLACE and XIQ_LOOK: numbers of `Place` and `Clips`.
    let mut panels = Panels { mirrored: set("XIQ_MIRRORED").is_some(), ..Default::default() };
    panels.spots[Which::Xlip as usize] = Place::ALL[number("XIQ_PLACE").unwrap_or(2)].into();
    p.look = Clips::ALL[number("XIQ_LOOK").unwrap_or(0)];
    let screen = set("XIQ_SCREEN").and_then(|v| v.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))).unwrap_or((2560, 1600));
    p.pick = match set("XIQ_PICK").as_deref() {
        Some("part" | "carry") => p.edit(&p.source().unwrap()).parts().last().map_or(Pick::Nothing, |l| Pick::Part(l.0, l.1)),
        Some("several") => Pick::Parts(Many::of([0, 2])),
        Some("mark") => Pick::Part(length * 0.32, length * 0.38),
        Some("cut") => Pick::Cut(1),
        Some("split") => Pick::Cut(0),
        Some("frame") => Pick::Frame,
        Some("zoom") => Pick::Block(Sort::Zooms, 0),
        Some("text") => Pick::Block(Sort::Texts, 0),
        Some("song") => Pick::Block(Sort::Songs, 0),
        Some("sound") => Pick::Sound(Picked { track: 0, from: length * 0.1, to: length * 0.25 }),
        Some("track") => Pick::Track(1),
        _ => Pick::Nothing,
    };
    p.sharing = set("XIQ_PICK").as_deref() == Some("size");
    if let (Some("carry"), Some((from, to))) = (set("XIQ_PICK").as_deref(), p.mark()) {
        p.hold = Some((Hold::Carry { from, to, grip: 1.0, at: length * 0.33, moved: true }, Rect::new(0, 0, 9, 9)));
        p.landing = p.edit(&p.source().unwrap()).place_near(&[(from, to)], length * 0.33);
    }
    let shape = p.shape(screen, &panels);
    p.grid = (shape.content.w, shape.content.h);
    p.show_selected(true);
    if let Some((a, b)) = set("XIQ_SPAN").and_then(|v| v.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))) {
        p.roll.put(Span(a, b), length);
    }
    if let Some(at) = set("XIQ_SKIM").and_then(|v| v.parse().ok()) {
        p.skim.look(at);
    }
    let (w, size) = (app.xlip.worker.as_ref().unwrap(), (shape.strip.w, shape.strip.h));
    p.fit_frames(&shape, sc);
    p.renew(Some(w));
    p.turn = p.to_play(p.at).map_or(0, |what| w.play(what, true));
    let seen = p.seen_of(p.roll.to(length), size.0);
    while (p.frame.is_none() || p.heard.waits() || !p.reels.whole(&seen, size.1)) && start.elapsed() < Duration::from_secs(20) {
        if let Some((path, length, batch)) = p.reels.due(&seen, size.1) {
            let turn = w.film(crate::services::xlip::film::Stills { path: path.clone(), apart: reel::apart(batch.level, length), first: batch.first, count: batch.count });
            p.reels.asked(path, turn, batch);
        }
        std::thread::sleep(Duration::from_millis(5));
        for done in w.take() {
            match done {
                Done::Still { turn, n, px } => p.reels.put(turn, n, px, &seen),
                Done::Stills { turn } => p.reels.over(turn),
                Done::Heard { path, sound } => p.heard.put(path, sound),
                Done::Frame { px, .. } => p.frame = Some((px, p.frame_size)),
                _ => {}
            }
        }
    }
    p.renew(None);
    p.write_on();
    // XIQ_SONGS: files that are put one over the other, or `choose`.
    if set("XIQ_SONGS").as_deref() == Some("choose") {
        app.choose_song(2.0);
        let names = ["Night Drive", "Sunrise over the very long and winding road (extended mix)", "Untitled 3"];
        let all = (0..40).map(|k| crate::services::xlip::song::File { path: format!("/{k}").into(), name: names[k % 3].into(), folder: ["Music", "Downloads"][k % 2].into(), saved: 0 });
        app.xlip.panel.as_mut().unwrap().songs_found(all.collect());
    }
    let p = app.xlip.panel.as_mut().unwrap();
    if let Some(down) = set("XIQ_DOWN").and_then(|v| v.parse().ok()) {
        p.pos.set(down);
    }
    p.large = set("XIQ_LARGE").is_some();
    p.keys = set("XIQ_KEYS").is_some();
    let over = match set("XIQ_OVER").as_deref() {
        Some("text") => Some(Act::Blocks(Sort::Texts)),
        Some("zoom") => Some(Act::Blocks(Sort::Zooms)),
        Some("music") => Some(Act::Blocks(Sort::Songs)),
        Some("meet") => Some(Act::Meet(1)),
        _ => None,
    };
    let (content, hits) = layout(p, Rules { days: Some(14), gigabytes: None }, Some(&recorder()), shape, over.map(Target::Clip), &fonts, wallpaper::unix_now());
    let stand = crate::app::stand::Stand::new(panels.spot(Which::Xlip), shape.w, shape.h);
    let ((lw, lh), body) = (stand.surface(), stand.body());
    if set("XIQ_PLACES").is_some() {
        println!("all of it is {lw}x{lh}, in it the strip {:?} and the lanes {:?}", moved(shape.strip, body), moved(shape.lanes, body));
        hits.iter().for_each(|h| println!("{:?} at {:?}", h.target, moved(h.area, body)));
    }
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

/// What is pasted is out of the user's sight, and what is saved is not.
#[test]
fn only_a_copy_that_is_saved_lies_among_the_clips() {
    let dir = std::env::temp_dir().join(format!("xiq-xlip-saved-{}", std::process::id()));
    let (clips, hidden) = (dir.join("Clips"), dir.join("pasted"));
    [&clips, &hidden].into_iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
    let clip = clips.join("Overwatch 2026-12-24 09-05-00.mp4");
    std::fs::write(&clip, b"a clip").unwrap();
    let mut app = app(1);
    app.xlip.pasted = Some(hidden.clone());
    let p = app.xlip.panel.as_mut().unwrap();
    let known = p.found.values().next().unwrap().clone();
    (p.dir, p.clips[0].path) = (clips.clone(), clip.clone());
    p.found.insert(clip.clone(), known);
    assert_eq!([Goal::Paste, Goal::Drag, Goal::Save].map(|g| app.xlip.place(g).unwrap()), [hidden.clone(), hidden.clone(), clips.join(COPIES)]);

    // As it was recorded there is nothing to save.
    app.xlip_act(Act::Make);
    assert!(!clips.join(COPIES).exists() && app.xlip.panel.as_ref().unwrap().note.starts_with("Nothing to save"));
    // Made to be pasted, then saved: that very file, and only once.
    app.xlip_act(Act::Height(2));
    let copy = hidden.join("Overwatch 2026-12-24 09-05-00 1080p.mp4");
    std::fs::write(&copy, b"a copy").unwrap();
    app.xlip.made = Some(Made { clip: clip.clone(), edit: edit_of(&app).asked(), to: copy.clone() });
    for said in ["Saved in Videos/Clips/Shared: ", "It is in Videos/Clips/Shared already"] {
        app.xlip_act(Act::Make);
        let note = &app.xlip.panel.as_ref().unwrap().note;
        assert!(note.starts_with(said), "{note}");
    }
    let saved = clips.join(COPIES).join(copy.file_name().unwrap());
    assert_eq!(app.xlip.shared(), Some(saved.clone()));
    std::fs::remove_file(&copy).unwrap();
    assert_eq!((std::fs::read(&saved).unwrap(), std::fs::read_dir(clips.join(COPIES)).unwrap().count()), (b"a copy".to_vec(), 1));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Where it is on the surface of a body there.
fn moved(r: Rect, body: Rect) -> Rect {
    Rect { x: r.x + body.x, y: r.y + body.y, ..r }
}

/// Some of all that can be done, for the preview.
fn edited(p: &mut Panel, length: f64) {
    p.change(|e, of| {
        e.set_start(length * 0.03);
        for share in [0.3, 0.7] {
            e.split(length * share);
        }
        e.cut(length * 0.45, length * 0.55);
        (e.cuts[0].way, e.cuts[0].takes) = (Way::Fade, 10);
        e.pace(length * 0.55, length * 0.7, 0.5);
        (e.opens, e.closes) = (5, 0);
        e.frame.x = 0.4;
        e.zooms.push(Zoom { from: length * 0.22, to: length * 0.36, ..Zoom::default() });
        e.zooms.push(Zoom { from: length * 0.75, to: length * 0.85, by: 1.5, ..Zoom::default() });
        for (k, words) in ["Wait for it...", "WHAT A SHOT"].into_iter().enumerate() {
            let from = length * (0.24 + 0.5 * k as f64);
            e.texts.push(Text { from, to: from + length * 0.15, text: words.into(), look: k as u8, colour: k as u8, size: 10, y: 0.2 + 0.6 * k as f64, ..Text::default() });
        }
        e.voices.iter_mut().for_each(|v| v.on = true);
        e.voices.iter_mut().take(1).for_each(|v| v.put(Part { from: length * 0.1, to: length * 0.25, percent: 25, fade: 5 }));
        e.voices.iter_mut().skip(1).for_each(|v| v.volume = 60);
        e.set_end(length * 0.97, of);
    });
}

/// An app with a clip open that `tracks` programs are heard in, its lanes shown.
pub(super) fn mixing(tracks: usize) -> (AppState, Source) {
    let names = ["Overwatch", "Discord", "Spotify", "A browser with quite a long name", "Microphone", "mpv", "Steam", "Others"];
    let of = Source { tracks: names[..tracks].iter().map(|n| n.to_string()).collect(), plain: true, ..OF };
    let mut app = app(3);
    let p = app.xlip.panel.as_mut().unwrap();
    let path = p.path().unwrap().clone();
    let still = p.found[&path].as_ref().unwrap().1.clone();
    p.found.insert(path.clone(), Some((of.clone(), still)));
    p.heard.put(path, Sound { waves: Arc::new(vec![vec![0.5; 600]; tracks]), loud: vec![-16.0; tracks].into(), beats: [].into() });
    app.xlip_act(Tab::Edit.act());
    (app, of)
}

pub(super) fn drawn(app: &AppState, sw: u32) -> Vec<Hit> {
    let p = app.xlip.panel.as_ref().unwrap();
    layout(p, Rules::default(), Some(&recorder()), p.shape((sw, 1200), &Panels::default()), None, &fonts(), 0).1
}

/// All that is written on it.
pub(super) fn texts(app: &AppState, sw: u32) -> Vec<String> {
    let p = app.xlip.panel.as_ref().unwrap();
    let items = layout(p, Rules::default(), Some(&recorder()), p.shape((sw, 1200), &Panels::default()), None, &fonts(), 0).0;
    items.into_iter().filter_map(|i| if let crate::ui::scene::Item::Text { text, .. } = i { Some(text.to_string()) } else { None }).collect()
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
            let shape = app.xlip.panel.as_ref().unwrap().shape((sw, 1200), &Panels::default());
            for k in 0..tracks as u8 {
                let mut before = Vec::new();
                for act in [Act::Voice(k), Act::Track(k), Act::Volume(k), Act::Level(k), Act::Lane(k)] {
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
    assert_eq!(app.xlip.panel.as_ref().unwrap().pick, Pick::Nothing);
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

/// The clip that is open was recorded so.
fn recorded(app: &mut AppState, rate: u32) {
    app.xlip.panel.as_mut().unwrap().found.values_mut().flatten().for_each(|f| f.0.rate = rate);
}

#[test]
fn a_clip_is_as_smooth_as_it_was_recorded_and_no_smoother() {
    for (most, less) in [(30, 24), (60, 30), (120, 60)] {
        let mut app = app(1);
        recorded(&mut app, most);
        let of = Source { rate: most, ..OF };
        let rate = |app: &AppState| app.xlip.panel.as_ref().unwrap().edit(&of).rate;
        assert_eq!(rate(&app), most);
        // The buttons on both sides of it: less, and as much as there was.
        let rated = |h: &Hit| if let Target::Clip(Act::Rate(k)) = h.target { Some(RATES[k as usize]) } else { None };
        assert_eq!(drawn(&app, 1600).iter().filter_map(rated).collect::<Vec<_>>(), [less, most]);
        // And a step along it is one picture.
        app.xlip_act(Act::Step(true));
        assert!((app.xlip.panel.as_ref().unwrap().at - 1.0 / f64::from(most)).abs() < 1e-9);
    }
}

#[test]
fn what_is_left_of_the_disk_is_said_with_what_is_recorded() {
    let mut app = app(1);
    app.xlip_act(Tab::Recorder.act());
    let said = |app: &AppState| texts(app, 1600).into_iter().find(|t| t.contains("B now")).unwrap();
    assert!(!said(&app).contains("free"), "{}", said(&app));
    app.xlip.panel.as_mut().unwrap().room = Some(3_200_000_000);
    assert!(said(&app).ends_with("3.2 GB free on the disk"), "{}", said(&app));
    assert!(crate::services::sys::disk_free(Path::new("/")).is_some() && crate::services::sys::disk_free(Path::new("/no/such")).is_none());
}

#[test]
fn the_lanes_are_mixed_with_the_keys_alone() {
    let (mut app, of) = mixing(3);
    let press = |app: &mut AppState, keys: &[Key]| keys.iter().for_each(|k| app.xlip_key(k.clone()));
    press(&mut app, &[Key::Text("a".into()), Key::Down, Key::Down, Key::Down, Key::Text("m".into()), Key::Left, Key::Left, Key::Up, Key::Right]);
    let voices = app.xlip.panel.as_ref().unwrap().edit(&of).voices;
    let as_set: Vec<_> = voices.iter().map(|v| (v.on, v.volume)).collect();
    assert_eq!(as_set, [(true, 100), (false, 105), (true, 90)]);
    // No further than as loud as it goes, and nothing.
    press(&mut app, &vec![Key::Right; 40]);
    assert_eq!(app.xlip.panel.as_ref().unwrap().edit(&of).voices[1].volume, 200);
    press(&mut app, &vec![Key::Left; 50]);
    assert_eq!(app.xlip.panel.as_ref().unwrap().edit(&of).voices[1].volume, 0);
    // With no track picked they go along the clip again, and then to others.
    press(&mut app, &[Key::Text("a".into()), Key::Right]);
    let p = app.xlip.panel.as_ref().unwrap();
    assert!(p.pick == Pick::Nothing && (p.at - FRAME).abs() < 1e-9 && p.sel == 0);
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
    let (a, b) = app.xlip.panel.as_ref().unwrap().mark().unwrap();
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
    let (now, mark) = (p.shown(&OF), p.mark().unwrap());
    let gone = (now.0 - before.0) / now.length();
    assert!((gone - 0.35).abs() < 0.01 && (mark.1 - now.1).abs() < 0.01, "{gone} {now:?} {mark:?}");
    assert!(app.xlip_active());
    for _ in 0..2000 {
        app.step_xlip(1.0 / 60.0);
    }
    let p = app.xlip.panel.as_ref().unwrap();
    assert!(p.pull.is_none() && (p.mark().unwrap().1 - OF.length).abs() < 1e-6);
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
    assert_eq!(app.xlip.panel.as_ref().unwrap().mark(), Some((0.0, 15.0)));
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
    let mark = app.xlip.panel.as_ref().unwrap().mark().unwrap();
    assert!(mark.1 == 15.0 && (mark.0 - 9.0).abs() < 1e-6, "{mark:?}");
    drag(&mut app, Act::Strip, 0.3, (15.0 - 0.4) / 30.0);
    let mark = app.xlip.panel.as_ref().unwrap().mark().unwrap();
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
    let mark = app.xlip.panel.as_ref().unwrap().mark();
    drag(&mut app, Act::Ruler, 0.6, 0.8);
    let p = app.xlip.panel.as_ref().unwrap();
    assert!((p.at - 24.0).abs() < 1e-6 && p.mark() == mark && mark.is_some());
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
    let content = shape(1600, Tab::Clips).content;
    app.xlip.panel.as_mut().unwrap().grid = (content.w, content.h);
    for (key, n) in [(Key::Down, 12), (Key::Up, 5), (Key::End, 1), (Key::Up, 3), (Key::Home, 1)] {
        for _ in 0..n {
            app.xlip_key(key.clone());
        }
        let p = app.xlip.panel.as_mut().unwrap();
        p.pos.set(p.pos.target());
        let (sel, whole) = (p.sel as u16, p.rows().h);
        let card = hit(&app, Act::Card(sel));
        assert_eq!(card.area.h, whole, "{key:?} {sel}");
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
fn a_key_chosen_for_clips_or_sound_switches_them_on_and_says_so() {
    let mut rec = Recorder { on: false, ..recorder() };
    assert_eq!(key_taken(Keyed::Clip, "F6", &rec), (Some("clips"), "F6 saves a clip. Clips are switched on now".to_string()));
    assert!(key_taken(Keyed::Record, "F6", &rec).0.is_none(), "the other key has nothing to do with it");
    let (switch, said) = key_taken(Keyed::Sound, "F6", &rec);
    assert!(switch == Some("sound-clips") && said.contains("kept from now on"), "{said}");
    rec.on = true;
    rec.alone.as_mut().unwrap().on = true;
    assert_eq!(key_taken(Keyed::Clip, "F6", &rec), (None, "F6 saves a clip".to_string()));
    assert_eq!(key_taken(Keyed::Sound, "F6", &rec), (None, "F6 saves the last 30 s of sound".to_string()));
}

#[test]
fn only_an_xic_that_keeps_sound_alone_is_asked_to() {
    let fonts = fonts();
    let mut p = panel(1);
    p.tab = Tab::Recorder;
    let shape = p.shape((1600, 1200), &Panels::default());
    let shown = |rec: &Recorder| {
        let (_, hits) = layout(&p, Rules::default(), Some(rec), shape, None, &fonts, 1_000_000);
        hits.iter().filter(|h| matches!(h.target, Target::Clip(Act::OnlySound | Act::OnlySoundVoice | Act::Key(Keyed::Sound)))).count()
    };
    assert_eq!([shown(&recorder()), shown(&Recorder { alone: None, ..recorder() })], [3, 0]);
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
    p.sharing = true;
    for sw in [1024, 1280, 1600] {
        for (tab, note) in [(Tab::Clips, "Copied"), (Tab::Edit, "Copied"), (Tab::Edit, "")] {
            (p.tab, p.note) = (tab, note.into());
            let shape = shape(sw, tab);
            let (items, hits) = layout(&p, Rules::default(), None, shape, None, &fonts, 0);
            let at = |what: &str| {
                let place = |i: &crate::ui::scene::Item| match i {
                    crate::ui::scene::Item::Text { text, rect, .. } if text.contains(what) => Some(*rect),
                    _ => None,
                };
                items.iter().find_map(place).unwrap()
            };
            let copy = hits.iter().find(|h| h.target == Target::Clip(Act::Copy)).unwrap().area;
            if tab == Tab::Clips {
                assert!(at("about ").bottom() <= at(note).y, "{sw}: {:?} {:?}", at("about "), at(note));
            }
            let said = at(if note.is_empty() { "about " } else { note });
            assert!(said.bottom() <= copy.y, "{sw} {tab:?}: {said:?} {copy:?}");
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

/// Pressed for real by the user, it is on the clipboard; pressed by a test it
/// is not on theirs.
#[test]
fn what_is_copied_as_it_is_is_offered_once_and_no_test_starts_a_program() {
    let mut app = app(1);
    app.xlip_act(Act::Copy);
    let copied: Vec<_> = app.started.iter().map(|argv| (argv[0].as_str(), argv.last().unwrap().as_str())).collect();
    assert!(matches!(copied[..], [("wl-copy", link)] if link.starts_with("file:///") && link.ends_with(".mp4")), "{copied:?}");
    assert!(app.children.is_empty());
}
