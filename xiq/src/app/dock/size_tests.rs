use super::*;
use crate::app::dock::{Edge, Plan};
use crate::config::Look;

fn every() -> impl Iterator<Item = (DockLook, Size)> {
    let sizes = HEIGHTS.into_iter().flat_map(|height| ICONS.map(|icons| Size { height, icons, width: None }));
    sizes.flat_map(|s| DockLook::ALL.iter().map(move |l| (*l, s)))
}

#[test]
fn a_size_is_read_back_within_what_is_offered() {
    let read = |v| Size::read(&v);
    assert_eq!(read(serde_json::Value::Null), Size::default());
    for size in [Size::default(), Size { height: 60, icons: 83, width: Some(80) }] {
        assert_eq!(read(size.kept()), size);
    }
    let wrong = serde_json::json!({"height": 0, "icons": 9999, "width": 255});
    assert_eq!(read(wrong), Size { height: 36, icons: 83, width: Some(100) });
}

/// With nothing chosen for either.
#[test]
fn a_dock_is_as_high_as_the_bar_at_first() {
    assert_eq!(Size::default().height, size::Size::default().height);
    assert_eq!(read_height(serde_json::json!({"icons": 60})), size::Size::default().height);
}

fn read_height(v: serde_json::Value) -> u8 {
    Size::read(&v).height
}

/// Which is what has it match the bar.
#[test]
fn one_reaches_as_far_into_the_screen_as_the_bar_of_the_same_height() {
    for h in HEIGHTS {
        for &look in DockLook::ALL.iter().filter(|l| **l != DockLook::Shelf) {
            for icons in ICONS {
                let size = Size { height: h, icons, width: None };
                assert_eq!(Plan::new(look, size, Edge::Bottom, 3, 1920, 0).deep(), h as u32, "{look:?} {size:?}");
            }
        }
    }
}

#[test]
fn the_icons_and_marks_fit_at_every_size() {
    for (look, size) in every() {
        let m = Measures::new(look, size);
        assert!(m.icon >= 16 && m.lift > m.off && m.cell >= m.icon + 2 * m.beside, "{look:?} {size:?}");
        assert!(m.mark - 1.5 >= m.off as f32 && m.mark + 1.5 <= m.lift as f32, "{look:?} {size:?}: {} of {}", m.mark, m.lift);
        assert!(look == DockLook::Shelf || m.lift + m.icon + m.beside <= m.off + m.thick, "{look:?} {size:?}");
    }
    for height in HEIGHTS {
        let icon = |icons| Measures::new(DockLook::Curved, Size { height, icons, width: None }).icon;
        assert!(ICONS.windows(2).all(|w| icon(w[0]) < icon(w[1])), "{height:?}: each is larger than the one before");
    }
}

#[test]
fn a_width_is_a_share_of_the_edge_but_never_less_than_its_icons_need() {
    let long = |look, width, icons: usize| {
        let size = Size { width, ..Size::default() };
        Plan::new(look, size, Edge::Bottom, icons, 1920, 0).surface().0
    };
    let most = 1920 - 2 * gaps().0;
    let need = long(DockLook::Floating, None, 4);
    assert_eq!([Some(40), Some(100)].map(|w| long(DockLook::Floating, w, 4)), [most * 40 / 100, most]);
    assert!(long(DockLook::Floating, Some(40), 30) == long(DockLook::Floating, None, 30) && need < most * 40 / 100);
    for look in [DockLook::Islands, DockLook::Tabs, DockLook::Full, DockLook::Curved] {
        assert_eq!(long(look, Some(40), 4), long(look, None, 4), "{look:?}");
    }
}
