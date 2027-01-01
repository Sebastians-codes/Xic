use super::*;

fn bar(window: u32, title: &str, wide: i32) -> BarTitle {
    BarTitle { window, title: title.into(), app_id: "foot".into(), output: "nested".into(), room: (wide, 32) }
}

fn meet(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

#[test]
fn every_piece_has_a_place_of_its_own_on_the_surface() {
    let titles: Vec<BarTitle> = (0..20).map(|n| bar(n, "a", 40 + 23 * n as i32)).collect();
    let sheet = sheet(&titles.iter().collect::<Vec<_>>(), (0, 0)).unwrap();
    assert_eq!(sheet.pieces.len(), 24);
    for (k, &(part, at)) in sheet.pieces.iter().enumerate() {
        assert!(at[0] >= 0 && at[0] + at[2] <= sheet.size.0 && at[1] + at[3] <= sheet.size.1, "{part:?}");
        assert!(sheet.pieces[..k].iter().all(|p| p.0 != part && !meet(p.1, at)), "{part:?}");
    }
    for t in &titles {
        let found = sheet.pieces.iter().find(|p| p.0 == BarPart::Title(t.window)).unwrap();
        assert_eq!((found.1[2], found.1[3]), t.room);
    }
}

#[test]
fn a_surface_is_of_another_size_only_now_and_then() {
    let size = |count: u32, was| {
        let titles: Vec<BarTitle> = (0..count).map(|n| bar(n, "a", 200)).collect();
        sheet(&titles.iter().collect::<Vec<_>>(), was).map(|s| s.size)
    };
    assert_eq!(size(0, (480, 256)), None, "none at all");
    let few = size(1, (0, 0)).unwrap();
    assert!((2..=7).all(|n| size(n, few) == Some(few)));
    let more = size(8, few).unwrap();
    assert!(more.1 > few.1);
    assert_eq!(size(1, more), Some(more), "never smaller");
}

/// Where what a title is drawn of is, in a room `w` wide at 50, and its text.
fn laid(t: &BarTitle, icon: bool, w: u32) -> (Vec<Rect>, String) {
    let px = std::sync::Arc::new(vec![0u32; 18 * 18]);
    let mut out = Vec::new();
    title(t, icon.then_some(&px), (50, 32, w, 32), &crate::ui::scene::test_fonts(), &mut out);
    let mut said = String::new();
    let rects = out.iter().map(|i| match i {
        Item::Image { rect, .. } => *rect,
        Item::Text { rect, text, .. } => {
            said = text.clone();
            *rect
        }
        _ => panic!("an icon and a text alone"),
    });
    (rects.collect(), said)
}

#[test]
fn a_title_stays_in_its_room_whatever_that_is() {
    let long = bar(1, "a title much longer than any window is wide", 0);
    for w in 1..300 {
        for icon in [true, false] {
            let (rects, _) = laid(&long, icon, w);
            assert!(rects.iter().all(|r| r.x >= 50 && r.right() <= 50 + w && r.y >= 32 && r.y + r.h <= 64), "{w}: {rects:?}");
        }
    }
    assert!(laid(&long, true, 150).1.ends_with('…'));
    assert_eq!(laid(&bar(1, "ab", 0), true, 150).1, "ab");
}

#[test]
fn a_window_without_a_title_goes_by_its_app() {
    assert_eq!(laid(&bar(1, "", 0), true, 200).1, "foot");
}

#[test]
fn marks_stay_in_the_middle_of_their_cells_at_any_scale() {
    for s in [1.0, 1.25, 1.5, 2.0] {
        for part in PARTS {
            let mut out = Vec::new();
            mark(part, (16.0 / s, 16.0 / s), s, [255; 4], &mut out);
            assert!(!out.is_empty());
            for item in out {
                let Item::Line { x0, y0, x1, y1, .. } = item else { panic!("lines alone") };
                let near = |v: f32| (v * s - 16.0).abs() <= REACH + 0.01;
                assert!([x0, y0, x1, y1].into_iter().all(near), "{part:?} at {s}");
            }
        }
    }
}

/// `XIQ_PREVIEW=/path.ppm cargo test titlebar_preview -- --ignored`: bars of
/// several widths as the compositor puts them together, the last without the
/// focus. `XIQ_SCALE` is the UI's size.
#[test]
#[ignore]
fn titlebar_preview() {
    use crate::ui::render::fb::Framebuf;
    let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
    crate::config::accents::of_preview();
    let s = std::env::var("XIQ_SCALE").ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(1.0);
    let fonts = crate::ui::scene::test_fonts();
    let bars = [(620, "xiq/src/app/titlebars.rs: a rather ordinary title", 1.0f32), (300, "A long title that has to be cut somewhere", 1.0), (120, "Narrow", 1.0), (620, "Without the focus", 0.55)];
    let titles: Vec<BarTitle> = bars.iter().zip(0..).map(|(b, n)| bar(n, b.1, (b.0 - 102).clamp(48, 480))).collect();
    let sheet = sheet(&titles.iter().collect::<Vec<_>>(), (0, 0)).unwrap();
    let icon = std::sync::Arc::new(vec![0xff5a_aaf0u32; (up(18, s) * up(18, s)) as usize]);
    let items = draw(&sheet, &titles.iter().map(|t| (t, Some(icon.clone()))).collect::<Vec<_>>(), s, &fonts);
    let mut fb = Framebuf::new(sheet.size.0 as u32, sheet.size.1 as u32);
    crate::ui::scene::CpuRenderer::new(&fonts).render(&items, &mut fb.view().with_scale(s));
    let (w, h) = (660u32, 200u32);
    let [r, g, b, _] = N::bg();
    let ground = [r, g, b];
    let mut out = vec![70u8; (w * h * 3) as usize];
    for (k, &(wide, _, strength)) in bars.iter().enumerate() {
        let (left, top) = (20, 12 + 46 * k as i32);
        for y in 0..32 {
            for x in 0..wide {
                let at = |part: BarPart, x: i32| {
                    let [px, py, pw, ph] = sheet.pieces.iter().find(|p| p.0 == part).unwrap().1;
                    if (0..pw).contains(&x) { fb.pixel((px + x) as u32, (py + y.min(ph - 1)) as u32) } else { 0 }
                };
                let buttons = [BarPart::Minimize, if k == 0 { BarPart::Maximize } else { BarPart::Restore }, BarPart::Close];
                let skip = if wide < 150 { 2 } else { 0 };
                let over = buttons.iter().enumerate().skip(skip).fold(at(BarPart::Title(k as u32), x), |o, (n, p)| o | at(*p, x - (wide - 6 - (3 - n as i32) * 32)));
                let i = (((top + y) * w as i32 + left + x) * 3) as usize;
                for (c, shift) in [16, 8, 0].into_iter().enumerate() {
                    let (a, v) = ((over >> 24) as f32 / 255.0, (over >> shift & 255) as f32);
                    out[i + c] = (v * strength + ground[c] as f32 * (1.0 - a * strength)).min(255.0) as u8;
                }
            }
        }
    }
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    ppm.extend(out);
    std::fs::write(path, ppm).unwrap();
}
