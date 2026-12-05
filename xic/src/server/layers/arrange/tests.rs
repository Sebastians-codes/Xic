use super::*;

const WHOLE: Rect = Rect::new(0, 0, 1000, 600);

fn one(wanted: Wanted) -> (Rect, Rect) {
    let mut items = [Item {
        key: (),
        wanted,
        mapped: true,
        at: Rect::default(),
    }];
    let left = arrange(WHOLE, &mut items);
    (items[0].at, left)
}

fn bar(anchor: u32, size: (i32, i32), exclusive: i32) -> Wanted {
    Wanted {
        layer: 2,
        size,
        anchor,
        exclusive,
        ..Wanted::default()
    }
}

#[test]
fn a_bar_stretches_between_its_edges_and_keeps_its_zone_and_margin() {
    let mut wanted = bar(TOP | LEFT | RIGHT, (0, 30), 30);
    let (at, left) = one(wanted);
    assert_eq!(at, Rect::new(0, 0, 1000, 30));
    assert_eq!(left, Rect::new(0, 30, 1000, 570));
    wanted.margin = [5, 10, 0, 10];
    let (at, left) = one(wanted);
    assert_eq!(at, Rect::new(10, 5, 980, 30));
    assert_eq!(left, Rect::new(0, 35, 1000, 565));
    let (at, left) = one(bar(BOTTOM, (200, 40), 40));
    assert_eq!(at, Rect::new(400, 560, 200, 40));
    assert_eq!(left, Rect::new(0, 0, 1000, 560));
    let (at, left) = one(bar(RIGHT | TOP | BOTTOM, (50, 0), 50));
    assert_eq!(at, Rect::new(950, 0, 50, 600));
    assert_eq!(left, Rect::new(0, 0, 950, 600));
}

#[test]
fn a_corner_two_opposite_edges_or_all_four_keep_nothing() {
    for anchor in [0, TOP | LEFT, LEFT | RIGHT, TOP | BOTTOM, 15] {
        let (_, left) = one(bar(anchor, (100, 100), 30));
        assert_eq!(left, WHOLE, "{anchor}");
    }
}

#[test]
fn others_make_way_for_zones_unless_they_ask_not_to_and_unmapped_ones_keep_none() {
    let panel = bar(TOP | LEFT | RIGHT, (0, 30), 30);
    let mut items = [
        bar(TOP | RIGHT, (100, 50), 0),
        bar(15, (0, 0), -1),
        panel,
        panel,
    ]
    .map(|wanted| Item {
        key: (),
        wanted,
        mapped: true,
        at: Rect::default(),
    });
    items[3].mapped = false;
    let left = arrange(WHOLE, &mut items);
    assert_eq!(left, Rect::new(0, 30, 1000, 570));
    assert_eq!(items[0].at, Rect::new(900, 30, 100, 50), "below the panel");
    assert_eq!(items[1].at, WHOLE, "under it");
    assert_eq!(items[3].at.loc.y, 30, "the next panel goes below");
}

#[test]
fn a_zone_larger_than_the_monitor_leaves_the_windows_something() {
    let (_, left) = one(bar(TOP, (100, 100), i32::MAX));
    assert_eq!((left.size.w, left.size.h), (1000, 1));
}

#[test]
fn a_length_left_open_needs_both_its_edges() {
    assert!(bar(TOP | LEFT | RIGHT, (0, 30), 0).sized());
    assert!(!bar(TOP | LEFT, (0, 30), 0).sized());
    assert!(!bar(LEFT | RIGHT, (0, 0), 0).sized());
    assert!(bar(0, (10, 10), 0).sized());
}

#[test]
fn a_surface_smaller_than_its_place_keeps_to_its_edge_or_the_middle() {
    let at = Rect::new(10, 20, 100, 50);
    assert_eq!(settle(at, (40, 10), 0), (40, 40));
    assert_eq!(settle(at, (40, 10), LEFT | TOP), (10, 20));
    assert_eq!(settle(at, (40, 10), RIGHT | BOTTOM), (70, 60));
    assert_eq!(settle(at, (40, 10), LEFT | RIGHT | TOP), (40, 20));
    assert_eq!(settle(at, (100, 50), 15), (10, 20));
}
