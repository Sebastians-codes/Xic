use super::*;
use crate::ui::scene::test_fonts;

fn inside(r: Rect, of: Rect) -> bool {
    r.x >= of.x && r.y >= of.y && r.right() <= of.right() && r.bottom() <= of.bottom()
}

fn window(id: u32, name: &str) -> Window {
    Window { id: id.to_string(), name: name.into(), focused: false, minimized: false }
}

#[test]
fn a_few_windows_have_pictures_as_large_as_they_get() {
    for column in [false, true] {
        for n in [1, 4] {
            let p = Plan::new(n, column, 1000);
            assert_eq!((p.cells.len(), p.more), (n, None));
            assert!(p.cells.iter().all(|c| c.picture.w == LARGEST || n == 4 && column), "{p:?}");
        }
        let one = Plan::new(1, column, 1000);
        let across = if column { one.size.0 } else { one.size.1 };
        assert_eq!(across, deepest(column));
    }
}

/// However many there are.
#[test]
fn all_of_it_goes_on_the_monitor_and_says_what_does_not() {
    for column in [false, true] {
        for n in 1..60 {
            let p = Plan::new(n, column, 1068);
            let (long, across) = if column { (p.size.1, p.size.0) } else { p.size };
            assert!(long <= 1068 && across <= deepest(column), "{n}: {:?}", p.size);
            assert_eq!(p.cells.len() + p.more.map_or(0, |m| m.1), n);
            let whole = Rect::new(0, 0, p.size.0, p.size.1);
            assert!(p.more.is_none_or(|(r, _)| inside(r, whole) && !p.cells.iter().any(|c| overlap(c.whole, r))));
            for (k, c) in p.cells.iter().enumerate() {
                assert!(c.picture.w >= LEAST && inside(c.whole, whole), "{n}: {c:?}");
                assert!([c.picture, c.title, c.close].iter().all(|r| inside(*r, c.whole)), "{c:?}");
                assert!(!overlap(c.title, c.close) && !overlap(c.picture, c.close) && !overlap(c.title, c.picture), "{c:?}");
                assert!(p.cells[..k].iter().all(|o| !overlap(o.whole, c.whole)), "{n}");
            }
        }
    }
    let widths: Vec<u32> = [2, 6, 7, 30].map(|n| Plan::new(n, false, 1068).cells[0].picture.w).into();
    assert!(widths.is_sorted_by(|a, b| a >= b) && widths[1] < widths[0], "smaller first: {widths:?}");
    assert!(Plan::new(7, false, 1068).more.is_none() && Plan::new(30, false, 1068).more.is_some());
}

fn overlap(a: Rect, b: Rect) -> bool {
    let r = Rect::intersect(a, b);
    r.w > 0 && r.h > 0
}

#[test]
fn even_where_there_is_no_room_one_is_there() {
    assert_eq!(Plan::new(3, false, 40).cells.len(), 1);
}

#[test]
fn a_title_is_cut_to_its_place_and_can_be_closed_only_under_the_pointer() {
    let fonts = test_fonts();
    let p = Plan::new(2, false, 1000);
    let windows = [window(1, &"a long title ".repeat(9)), window(2, "b")];
    let titles = |items: &[Item]| -> Vec<String> { items.iter().filter_map(|i| if let Item::Text { text, .. } = i { Some(text.clone()) } else { None }).collect() };
    let crosses = |hover| p.draw(&windows, hover, (0, 0), &fonts).0.iter().filter(|i| matches!(i, Item::Icon { .. })).count();
    let (items, hits) = p.draw(&windows, None, (30, 40), &fonts);
    assert!(titles(&items)[0].ends_with('…') && titles(&items)[1] == "b");
    assert_eq!([None, Some(Target::Preview(1)), Some(Target::PreviewClose(0)), Some(Target::Preview(2))].map(crosses), [0, 1, 1, 0]);
    // The button is in the middle of what goes to the window, and before it.
    let button = p.cells[1].close;
    let on = |r: &Rect| inside(Rect::new(button.x + 30, button.y + 40, button.w, button.h), *r);
    assert_eq!(hits.iter().find(|(r, _)| on(r)).map(|h| h.1), Some(Target::PreviewClose(1)));
    let (x, y) = (button.x as f64, button.y as f64);
    assert_eq!(p.at(x + 1.0, y + 1.0), Some(Target::PreviewClose(1)));
    assert_eq!(p.at(x - 1.0, y + 1.0), Some(Target::Preview(1)));
    assert_eq!(p.at(1.0, 1.0), None);
}

/// `XIQ_PREVIEW=/path.ppm cargo test previews_preview -- --ignored`: the panel
/// over a picture, with colours for the windows' own; `XIQ_WINDOWS` how many,
/// `XIQ_COLUMN` one over another, `XIQ_SCALE` the UI's size, `XIQ_ALPHA` the
/// background's.
#[test]
#[ignore]
fn previews_preview() {
    use crate::ui::render::deco::{Cache, Deco, Open};
    use crate::ui::render::fb::Framebuf;
    use crate::ui::scene::CpuRenderer;
    let Ok(path) = std::env::var("XIQ_PREVIEW") else { return };
    crate::config::accents::of_preview();
    let number = |name: &str, or: f32| std::env::var(name).ok().and_then(|v| v.parse::<f32>().ok()).unwrap_or(or);
    let (n, s, fonts) = (number("XIQ_WINDOWS", 4.0) as usize, number("XIQ_SCALE", 1.0), test_fonts());
    let column = number("XIQ_COLUMN", 0.0) > 0.0;
    let p = Plan::new(n, column, number("XIQ_ROOM", 1000.0) as u32);
    let names = ["~/source/projects/xic: cargo test --workspace", "htop", "nvim SPEC.md", "journalctl --user -f"];
    let mut windows: Vec<Window> = (0..p.cells.len()).map(|k| window(k as u32, names[k % 4])).collect();
    windows[0].focused = true;
    windows[n.min(4).min(p.cells.len()) - 1].minimized = true;
    let hover = Some(if p.cells.len() > 1 { Target::PreviewClose(1) } else { Target::Preview(0) });
    let (mut items, _) = p.draw(&windows, hover, (28, 28), &fonts);
    if let Item::Card { color, .. } = &mut items[0] {
        color[3] = number("XIQ_ALPHA", color[3] as f32) as u8;
    }
    // Stand-ins for what the compositor draws, one of another shape.
    let tints = [[30, 32, 48], [24, 60, 60], [64, 40, 70], [70, 60, 30]];
    for (k, c) in p.cells.iter().enumerate() {
        let [r, g, b] = tints[k % 4];
        let at = Rect::new(c.picture.x + 28, c.picture.y + 28, c.picture.w, c.picture.h);
        let at = if k == 2 { Rect::new(at.x + at.w / 4, at.y, at.w / 2, at.h) } else { at };
        items.push(fill(at, [r, g, b, 255], PICTURE_RADIUS));
    }
    let up = |v: u32| crate::app::up(v, s);
    let (w, h) = (up(p.size.0 + 56), up(p.size.1 + 56));
    let mut fb = Framebuf::new(w, h);
    let mut cache = Cache::default();
    let deco = Deco { line: N::border::line(), shadow: true, sheen: false };
    let mut b = fb.view().with_scale(s);
    cache.under(&mut b, &items[..1], deco, Open::NONE, &fonts);
    CpuRenderer::new(&fonts).render(&items, &mut b);
    cache.over(&mut b, deco);
    let mut ppm = format!("P6 {w} {h} 255\n").into_bytes();
    for y in 0..h {
        for x in 0..w {
            let (over, t) = (fb.pixel(x, y), (x + y) as f32 / (w + h) as f32);
            let under = [70.0 + 90.0 * t, 110.0 + 40.0 * t, 150.0 - 40.0 * t];
            ppm.extend([16, 8, 0].into_iter().zip(under).map(|(shift, u)| ((over >> shift & 255) as f32 + u * (1.0 - (over >> 24) as f32 / 255.0)).min(255.0) as u8));
        }
    }
    std::fs::write(path, ppm).unwrap();
}
