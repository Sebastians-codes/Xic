use super::*;
use crate::app::{BAR_STYLES, STYLE_CURVED, STYLE_FULL};
use crate::bar::full::turn;
use crate::bar::notch::Look;
use crate::bar::parts::Side;
use crate::bar::size::Size;
use crate::bar::status::hangs_at;
use crate::bar::syspanel::TrayIcon;
use crate::model::BarModel;
use crate::services::sys::Stats;
use crate::ui::scene::ScreenEdge;

const SIDES: [ScreenEdge; 2] = [ScreenEdge::Left, ScreenEdge::Right];
const DATE: &str = "TUE · DEC 29";

fn laid(at: ScreenEdge, style: u8, high: u32, size: Size, parts: Parts) -> Laid {
    let stats = Stats { battery: Some((0.84, true)), ..Default::default() };
    let model = BarModel { clock: "21:30".into(), date: DATE.into(), has_backlight: true, has_pulse: true, vol: 0.5, ..Default::default() };
    let look = Look { alpha: 1.0, ws: &Default::default(), vol: 0.5, bright: 0.7, mute: 0.0, night: 0.0, heart: Default::default(), lit: Default::default() };
    let tray = [TrayIcon { px: None, title: "a".into() }];
    let (fonts, snap) = (crate::ui::scene::test_fonts(), Default::default());
    let v = Show { model: &model, look: &look, output: "A", stats: &stats, snap: &snap, tray: &tray, title: Some("a window"), style, size, at, pinned: None, fonts: &fonts };
    full::layout(&v, &parts, Some(("Artist — Song", 1.0)), high)
}

fn usual(at: ScreenEdge, style: u8) -> Laid {
    laid(at, style, 1080, Size::default(), Parts::usual(style))
}

/// What says or shows something, from the top down.
fn spans(l: &Laid) -> Vec<(u32, u32)> {
    let of = |it: &Item| match it {
        Item::Text { rect, .. } | Item::Icon { rect, .. } | Item::Panel { rect, tag: Some(Target::Tray(_) | Target::Volume | Target::Brightness), .. } => Some((rect.y, rect.bottom())),
        _ => None,
    };
    let mut spans: Vec<_> = l.items.iter().filter_map(of).collect();
    // (xic's mark is of two that lie on each other.)
    spans.sort();
    spans.dedup();
    spans
}

/// Whatever the bar's style and size and the screen's, nothing lies on
/// anything, and all of it is in the bar or one of its pieces.
#[test]
fn nothing_lies_on_anything_however_little_room_there_is() {
    let (mut full, mut empty) = (Parts::usual(STYLE_FULL), Parts::usual(STYLE_FULL));
    for part in [Part::Workspaces, Part::Net, Part::Volume, Part::Battery] {
        full.put(part, Side::Middle, Some(Part::Date));
    }
    empty.put(Part::Clock, Side::Right, Some(Part::Tray));
    empty.put(Part::Date, Side::Left, None);
    for style in STYLE_FULL..BAR_STYLES.len() as u8 {
        for high in [600, 768, 1080, 1440] {
            for (width, height, zoom) in [(40, 36, 85), (60, 36, 140), (100, 44, 100), (100, 60, 140)] {
                for (at, parts) in SIDES.into_iter().flat_map(|at| [Parts::usual(style), full, empty].map(|parts| (at, parts))) {
                    let size = Size { width, height, zoom };
                    let l = laid(at, style, high, size, parts);
                    let (spans, case) = (spans(&l), format!("{at:?} {style} {high} {size:?} {parts:?}"));
                    assert!(spans.windows(2).all(|s| s[0].1 <= s[1].0), "{case}: {spans:?}");
                    assert!(spans.iter().all(|s| l.holds.iter().any(|r| s.0 >= r.x && s.1 <= r.right())), "{case}: {spans:?} in {:?}", l.holds);
                    assert!(l.holds.iter().all(|r| r.right() <= high), "{case}: {:?}", l.holds);
                }
            }
        }
    }
}

/// Nothing is wider than the bar: a text is drawn smaller instead.
#[test]
fn all_of_it_is_within_the_bar_s_width() {
    let fonts = crate::ui::scene::test_fonts();
    for at in SIDES {
        for zoom in [85, 140] {
            let size = Size { zoom, ..Size::default() };
            let l = laid(at, STYLE_CURVED, 1080, size, Parts::usual(STYLE_CURVED));
            let bar = turn(at, size.h(), l.holds[0]);
            for it in &l.items[l.shapes.len()..] {
                match it {
                    Item::Text { text, size, family, tracking, .. } => assert!(fonts.measure(*family, text, *size, *tracking) <= bar.w, "{text}"),
                    Item::Icon { rect, .. } | Item::Panel { rect, .. } => assert!(rect.x >= bar.x && rect.right() <= bar.right(), "{at:?}: {rect:?} in {bar:?}"),
                    _ => {}
                }
            }
        }
    }
}

#[test]
fn the_clock_is_in_lines_and_no_name_or_title_is_told() {
    let l = usual(ScreenEdge::Left, STYLE_CURVED);
    let said: Vec<&str> = l.items.iter().filter_map(|it| if let Item::Text { text, .. } = it { Some(text.as_str()) } else { None }).collect();
    assert_eq!(said[..4], ["21", "30", "TUE", "29"]);
    assert!(!said.contains(&"a window"));
    let (top, high) = l.middle;
    assert!((top + high / 2).abs_diff(540) <= 1, "in the middle of the screen");
    let song = l.np_zone.expect("the song's note");
    assert!(song.bottom() <= top);
}

#[test]
fn a_date_without_a_day_of_the_month_is_told_as_it_is() {
    assert_eq!((days(DATE), days("TUE"), days("")), (("TUE", Some("29")), ("TUE", None), ("", None)));
}

/// Pointing anywhere across the bar counts, and what hangs from an icon hangs
/// beside it.
#[test]
fn the_pointer_finds_each_part_all_across_the_bar() {
    let (wide, l) = (Size::default().h(), usual(ScreenEdge::Right, STYLE_CURVED));
    let hits = hit_targets(&l.items, wide);
    for part in [Part::Net, Part::Battery, Part::System] {
        let hit = hits.iter().find(|h| h.target == Target::Open(part)).expect("its icon");
        let beside = hangs_at(&l.items, part, ScreenEdge::Right).unwrap();
        assert_eq!((hit.area.x, hit.area.w), (0, wide));
        assert!(hit.area.y <= beside && beside < hit.area.bottom(), "{part:?}");
    }
    assert!(hits.iter().any(|h| h.target == Target::Pulse && (h.area.x, h.area.w) == (0, wide)), "the heart too");
    let level = hits.iter().find(|h| h.target == Target::Volume).unwrap();
    assert!(level.track.h > level.track.w, "it is dragged up and down");
}

#[test]
fn the_clock_stands_where_it_is_put_and_the_song_s_note_in_the_middle_then() {
    let mut parts = Parts::usual(STYLE_CURVED);
    parts.put(Part::Clock, Side::Right, None);
    parts.put(Part::Date, Side::Right, None);
    let l = laid(ScreenEdge::Left, STYLE_CURVED, 1080, Size::default(), parts);
    let song = l.np_zone.expect("the song's note");
    assert!((song.y + song.h / 2).abs_diff(540) <= 1, "{song:?}");
    assert!(l.hours[0].unwrap() > 900 && l.hours[0] == l.hours[1]);
}
