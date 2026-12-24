use std::sync::Arc;

use super::view::{date_at, fit, layout, title, F, PAD};
use super::*;
use crate::services::xlip::edit::Cut;
use crate::services::xlip::join::Way;

const OF: Source = Source { length: 30.0, w: 2560, h: 1600, tracks: Vec::new(), plain: false, bytes: 225_000_000 };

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
fn app(n: usize) -> AppState {
    let mut app = AppState::default();
    app.xlip.panel = Some(panel(n));
    app
}

fn edit_of(app: &AppState) -> Edit {
    app.xlip.panel.as_ref().unwrap().edit(&OF)
}

fn recorder() -> Recorder {
    Recorder { on: true, key: "Mod+Shift+P".into(), seconds: "30".into(), megabits: "60".into(), sound: "all".into(), microphone: false }
}

#[test]
fn everything_is_inside_and_can_be_reached() {
    let fonts = fonts();
    for sw in [1280, 1600, 2560] {
        for n in [0, 1, 40] {
            let shape = Shape::new(sw);
            let mut p = panel(n);
            p.mark = Some((3.0, 5.0));
            p.sel = n / 2;
            p.pos.set(p.sel as f32);
            let rec = recorder();
            let of_a_clip: [&[Act]; 5] = [&[Act::Card(0)], &[Act::Speed(6), Act::KeepOnly, Act::StartHere, Act::Step(true), Act::Zoom(true)], &[Act::Quick(1)], &[Act::Height(3), Act::Size(2), Act::Bits(true)], &[]];
            for (tab, own) in TABS.into_iter().zip(of_a_clip) {
                p.tab = tab;
                p.found.values_mut().flatten().for_each(|f| f.0.tracks = vec!["Overwatch".into(), "Discord".into()]);
                let (_, hits) = layout(&p, Rules::default(), Some(&rec), shape, shape.h, None, &fonts, 1_000_000);
                for h in &hits {
                    assert!(h.area.x + 8 >= F + PAD && h.area.right() <= F + shape.w - PAD + 8 && h.area.bottom() <= shape.h, "{sw} {n}: {h:?}");
                }
                let has = |a: Act| hits.iter().any(|h| h.target == Target::Clip(a));
                assert!((0..5).all(|k| has(Act::Tab(k))));
                let always = [Act::Player, Act::Start, Act::End, Act::CutOut, Act::Copy, Act::Make, Act::Rename, Act::Delete, Act::Size(1), Act::Size(3)];
                let own = own.iter().filter(|a| **a != Act::Card(0) || p.sel < 2);
                assert!(always.iter().chain(own).all(|a| has(*a) == (n > 0)), "{sw} {n} {tab:?}");
                let settings = [Act::Record, Act::Key, Act::Microphone, Act::Whose(2), Act::Days(true), Act::Gigabytes(false)];
                assert!(settings.into_iter().all(|a| has(a) == (tab == Tab::Recorder)), "{tab:?}");
            }
        }
    }
}

#[test]
fn nothing_that_is_pressed_overlaps_another() {
    let fonts = fonts();
    let shape = Shape::new(1600);
    let rules = Rules { days: Some(14), gigabytes: Some(100) };
    let mut p = panel(3);
    for tab in TABS {
        p.tab = tab;
        let (_, hits) = layout(&p, rules, Some(&recorder()), shape, shape.h, None, &fonts, 0);
        apart(&shape, &hits);
    }
}

fn apart(shape: &Shape, hits: &[Hit]) {
    for (i, a) in hits.iter().enumerate() {
        for b in &hits[i + 1..] {
            let both = Rect::intersect(a.area, b.area);
            let strip = |h: &Hit| h.area.y < shape.strip.bottom() + 5 && h.area.bottom() >= shape.strip.y;
            assert!(both.w == 0 || both.h == 0 || (strip(a) && strip(b)), "{a:?} {b:?}");
        }
    }
}

#[test]
fn the_large_view_fills_the_panel_and_escape_goes_back_first() {
    let mut app = app(1);
    app.xlip_key(Key::Text("f".into()));
    let shape = Shape::new(1600);
    let p = app.xlip.panel.as_ref().unwrap();
    let (_, hits) = layout(p, Rules::default(), None, shape, shape.h, None, &fonts(), 0);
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
    let shape = Shape::new(1600);
    let mut p = panel(1);
    p.tab = Tab::Quality;
    p.found.values_mut().for_each(|f| f.as_mut().unwrap().0.h = 1080);
    let (_, hits) = layout(&p, Rules::default(), None, shape, shape.h, None, &fonts, 0);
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
    while start.elapsed() < Duration::from_secs(20) && app.xlip.panel.as_ref().is_some_and(|p| p.strip.is_none() || p.waves.is_none() || !p.seen()) {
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
    if p.tab == Tab::Edit {
        p.change(|e, _| (e.speed, e.paces) = (1.0, Vec::new()));
        p.change(|e, of| e.pace(of.length * 0.6, of.length * 0.8, 0.25));
        p.mark = Some((length * 0.6, length * 0.8));
        if std::env::var_os("XIQ_CUT").is_some() {
            (p.mark, p.cut) = (None, Some(0));
            p.change_cut(|c| (c.way, c.to) = (Way::Fade, length * 0.5));
        }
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
    let shape = Shape::new(1600);
    let (items, _) = layout(p, Rules { days: Some(14), gigabytes: None }, Some(&recorder()), shape, shape.h, None, &fonts, wallpaper::unix_now());
    let (lw, lh) = (shape.w + 2 * F, shape.h);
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
    p.waves = Some((path, Arc::new(vec![vec![0.5; 600]; tracks])));
    app.xlip_act(Act::Tab(2));
    (app, of)
}

fn drawn(app: &AppState, sw: u32) -> Vec<Hit> {
    let shape = Shape::new(sw);
    layout(app.xlip.panel.as_ref().unwrap(), Rules::default(), Some(&recorder()), shape, shape.h, None, &fonts(), 0).1
}

fn hit(app: &AppState, act: Act) -> Hit {
    drawn(app, 1600).into_iter().find(|h| h.target == Target::Clip(act)).unwrap_or_else(|| panic!("no {act:?}"))
}

#[test]
fn every_track_has_a_lane_that_can_be_reached_and_is_inside() {
    for sw in [1280, 1600, 2560] {
        for tracks in [1, 3, 8] {
            let (app, _) = mixing(tracks);
            let hits = drawn(&app, sw);
            let shape = Shape::new(sw);
            for k in 0..tracks as u8 {
                let mut before = Vec::new();
                for act in [Act::Voice(k), Act::Volume(k), Act::Level(k), Act::Lane(k)] {
                    let h = hits.iter().find(|h| h.target == Target::Clip(act)).unwrap();
                    assert!(h.area.h >= 14 && h.area.x >= F && h.area.right() <= F + shape.w && h.area.bottom() <= shape.h - PAD, "{sw} {tracks}: {h:?}");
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
    assert!((p.span.unwrap().length() - 0.25).abs() < 0.01 && p.closing.is_some());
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
    assert_eq!(app.xlip.panel.as_ref().unwrap().span, None);
}

#[test]
fn a_mark_pulled_past_the_edge_brings_more_of_the_clip() {
    let mut app = app(1);
    let p = app.xlip.panel.as_mut().unwrap();
    p.at = 5.0;
    p.zoom(5.0, 8);
    let before = p.span.unwrap();
    let strip = hit(&app, Act::Strip);
    let right = strip.track.right() as f64;
    app.xlip_press(strip, right - 50.0, 5.0);
    for i in 0..20 {
        app.xlip_motion(right + 20.0 + i as f64, 5.0);
    }
    let p = app.xlip.panel.as_ref().unwrap();
    assert!(p.span.unwrap().0 > before.0 && p.mark.unwrap().1 > before.1, "{:?} {:?}", p.span, p.mark);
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
    app.xlip_act(Act::Tab(1));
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
    // A click elsewhere lets go; one on the part picks it.
    drag(&mut app, 0.2, 0.2);
    assert_eq!(app.xlip.panel.as_ref().unwrap().mark, None);
    drag(&mut app, 0.55, 0.55);
    app.xlip_act(Act::KeepOnly);
    let edit = edit_of(&app);
    assert!((edit.start - 15.0).abs() < 0.1 && (edit.end - 18.0).abs() < 0.1 && (edit.length() - 6.0).abs() < 0.1, "{edit:?}");
}

#[test]
fn a_cut_is_picked_and_its_sides_fade_into_each_other() {
    let mut app = app(1);
    app.xlip_act(Act::Tab(1));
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
