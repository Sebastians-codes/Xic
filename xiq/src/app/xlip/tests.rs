use std::sync::Arc;

use super::view::{date_at, fit, layout, title, F, PAD};
use super::*;

const OF: Source = Source { length: 30.0, w: 2560, h: 1600, sound: false, bytes: 225_000_000 };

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
    Recorder { on: true, key: "Mod+Shift+P".into(), seconds: "30".into(), megabits: "60".into() }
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
            let (_, hits) = layout(&p, Rules::default(), Some(&rec), shape, shape.h, None, &fonts, 1_000_000);
            for h in &hits {
                assert!(h.area.x + 8 >= F + PAD && h.area.right() <= F + shape.w - PAD + 8 && h.area.bottom() <= shape.h, "{sw} {n}: {h:?}");
            }
            let has = |a: Act| hits.iter().any(|h| h.target == Target::Clip(a));
            assert!([Act::Record, Act::Key, Act::Days(true), Act::Gigabytes(false)].into_iter().all(has));
            let of_a_clip = [Act::Player, Act::Start, Act::End, Act::CutOut, Act::Copy, Act::Make, Act::Delete, Act::Speed(6), Act::Height(3), Act::Size(3)];
            assert!(of_a_clip.into_iter().all(|a| has(a) == (n > 0)), "{sw} {n}");
        }
    }
}

#[test]
fn the_settings_row_does_not_overlap_itself() {
    let fonts = fonts();
    let shape = Shape::new(1600);
    let rules = Rules { days: Some(14), gigabytes: Some(100) };
    let (_, hits) = layout(&panel(3), rules, Some(&recorder()), shape, shape.h, None, &fonts, 0);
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
    assert!(r.w > shape.player.w * 3 / 2 && r.bottom() < shape.h, "{r:?}");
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
    assert_eq!(edit_of(&app).cuts, [(5.0, 15.0)]);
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
    while start.elapsed() < Duration::from_secs(20) && app.xlip.panel.as_ref().is_some_and(|p| p.strip.is_none() || !p.seen()) {
        std::thread::sleep(Duration::from_millis(20));
        app.on_xlip_readable();
    }
    let sc = std::env::var("XIQ_SCALE").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0);
    let p = app.xlip.panel.as_mut().unwrap();
    p.change(|e, of| {
        e.set_start(of.length * 0.1);
        e.cut(of.length * 0.4, of.length * 0.5);
        e.speed = 0.5;
        e.height = Some(1080);
        e.quality = Quality::Megabytes(50);
    });
    let length = p.source().unwrap().length;
    p.at = length * 0.3;
    p.mark = Some((length * 0.6, length * 0.7));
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
