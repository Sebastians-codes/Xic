use super::*;

const MONITOR: Size = Size { w: 1920, h: 1080 };

fn windows(n: usize, size: (i32, i32)) -> Vec<(usize, Size)> {
    let size = Size {
        w: size.0,
        h: size.1,
    };
    (0..n).map(|i| (i, size)).collect()
}

fn laid_out(windows: &[(usize, Size)], chosen: usize) -> Cards<usize> {
    let mut cards = Cards::default();
    cards.lay_out(MONITOR, windows, chosen);
    cards
}

fn inside(outer: Rect, r: Rect) -> bool {
    r.loc.x >= outer.loc.x
        && r.loc.y >= outer.loc.y
        && r.right() <= outer.right()
        && r.bottom() <= outer.bottom()
}

#[test]
fn a_few_windows_are_a_row_of_large_cards_in_the_middle() {
    let cards = laid_out(&windows(3, (1600, 1000)), 1);
    assert_eq!(cards.shown.len(), 3);
    let (left, right) = (cards.panel.loc.x, MONITOR.w - cards.panel.right());
    assert!((left - right).abs() <= 1);
    let [first, chosen] = [0, 1].map(|at| cards.shown[at].picture);
    assert_eq!(first.size, Size { w: 518, h: 324 });
    assert!(chosen.size.h > 324, "the chosen one is larger");
    let between = chosen.loc.x - first.right();
    assert!((1..GAP).contains(&between), "{between}");
}

#[test]
fn more_windows_get_smaller_cards_all_of_them_shown() {
    let cards = laid_out(&windows(5, (1600, 1000)), 0);
    assert_eq!(cards.shown.len(), 5);
    let tall = cards.shown[1].picture.size.h;
    let (lowest, tallest) = heights(MONITOR.h);
    assert!((lowest..tallest).contains(&tall), "{tall}");
}

#[test]
fn of_too_many_those_around_the_chosen_one_are_shown() {
    let windows = windows(20, (1600, 1000));
    let first = laid_out(&windows, 0);
    for chosen in 0..20 {
        let cards = laid_out(&windows, chosen);
        assert!(cards.shown.iter().any(|c| c.window == chosen));
        assert_eq!(cards.panel, first.panel, "the panel stays put");
        assert_eq!(cards.shown.len(), first.shown.len());
        let whole = Rect::new(0, 0, MONITOR.w, MONITOR.h);
        assert!(inside(whole, cards.panel));
        for card in &cards.shown {
            assert!(inside(cards.panel, card.picture), "{card:?}");
            assert!(inside(cards.panel, card.title), "{card:?}");
        }
    }
}

#[test]
fn neither_slivers_nor_banners() {
    let size = |w, h| Size { w, h };
    assert_eq!(width(size(10, 1000), 200), 120);
    assert_eq!(width(size(5000, 10), 200), 400);
    assert_eq!(width(size(0, 0), 200), 200);
    assert_eq!(width(size(i32::MAX, 1), 200), 400);
}

#[test]
fn a_point_picks_the_card_under_it_and_none_between() {
    let cards = laid_out(&windows(3, (1600, 1000)), 0);
    let r = cards.shown[2].picture;
    assert_eq!(cards.at(r.loc.x, r.loc.y), Some(2));
    let title = cards.shown[2].title;
    assert_eq!(cards.at(title.loc.x, title.bottom() - 1), Some(2));
    assert_eq!(cards.at(r.right() + 1, r.loc.y), None);
    assert_eq!(cards.at(cards.panel.loc.x, cards.panel.loc.y), None);
}

#[test]
fn nothing_to_choose_shows_nothing() {
    assert_eq!(laid_out(&[], 0), Cards::default());
    assert_eq!(laid_out(&windows(2, (100, 100)), 2), Cards::default());
}

#[test]
fn the_chosen_ones_ring_is_as_far_from_the_titles_as_the_others_and_touches_nothing() {
    for (high, shape) in [300, 1080, 2160]
        .into_iter()
        .flat_map(|h| [(300, 900), (800, 600), (1600, 500)].map(|s| (h, s)))
    {
        let mut cards = Cards::default();
        let monitor = Size {
            w: high * 16 / 9,
            h: high,
        };
        cards.lay_out(monitor, &windows(3, shape), 1);
        let [before, chosen, after] = cards.shown[..] else {
            panic!("three cards: {cards:?}");
        };
        let below = |c: Card<usize>, ring: i32| c.title.loc.y - c.picture.bottom() - ring;
        assert_eq!(below(chosen, AROUND), below(before, 0), "{high} {shape:?}");
        assert!(below(before, 0) > 0);
        assert!(chosen.picture.size.h > before.picture.size.h);
        assert!(chosen.picture.loc.y - AROUND > cards.panel.loc.y);
        assert!(chosen.picture.loc.x - AROUND > before.picture.right());
        assert!(chosen.picture.right() + AROUND < after.picture.loc.x);
        assert!(chosen.title.bottom() <= cards.panel.bottom());
        // Nor does a click fall through between a picture and its title.
        for card in [before, chosen, after] {
            let (x, y) = (card.title.loc.x + 1, card.title.loc.y - 1);
            assert_eq!(cards.at(x, y), Some(card.window));
        }
    }
}

#[test]
fn marks_stand_where_there_are_more_windows_clear_of_the_cards() {
    for n in [1, 3, 20] {
        for size in [(1600, 1000), (500, 1000), (3000, 500)] {
            let windows = windows(n, size);
            for chosen in 0..n {
                let cards = laid_out(&windows, chosen);
                let (first, last) = (cards.shown[0], cards.shown[cards.shown.len() - 1]);
                let [before, after] = cards.more;
                assert_eq!(before.is_some(), first.window > 0);
                assert_eq!(after.is_some(), last.window + 1 < n);
                for mark in [before, after].into_iter().flatten() {
                    assert!(inside(cards.panel, mark), "{mark:?} in {:?}", cards.panel);
                }
                let ring = AROUND;
                assert!(before.is_none_or(|m| m.right() < first.picture.loc.x - ring));
                assert!(after.is_none_or(|m| m.loc.x > last.picture.right() + ring));
            }
        }
    }
}
