use super::*;

/// Windows 1 to `count`, the highest used last, and so first.
fn used(count: u32) -> Switcher<u32> {
    let mut switcher = Switcher::default();
    for window in 1..=count {
        switcher.opened(window);
        switcher.used(window);
    }
    switcher
}

fn step(switcher: &mut Switcher<u32>, current: u32, back: bool) -> Option<u32> {
    switcher.step(Some(current), back, |_| true);
    switcher.chosen()
}

#[test]
fn a_step_and_the_end_go_to_the_window_used_before_and_back_again() {
    let mut switcher = used(3);
    assert_eq!(step(&mut switcher, 3, false), Some(2));
    assert_eq!(switcher.end(), Some(2));
    switcher.used(2);
    assert_eq!(step(&mut switcher, 2, false), Some(3));
}

#[test]
fn steps_go_round_the_row_both_ways() {
    let mut switcher = used(3);
    let forward: Vec<_> = (0..3).map(|_| step(&mut switcher, 3, false)).collect();
    assert_eq!(forward, [Some(2), Some(1), Some(3)]);
    assert_eq!(step(&mut switcher, 3, true), Some(1));
    switcher.end();
    assert_eq!(step(&mut switcher, 3, true), Some(1));
}

#[test]
fn choosing_changes_no_order() {
    let mut switcher = used(3);
    step(&mut switcher, 3, false);
    switcher.used(1);
    switcher.stay();
    assert_eq!(switcher.end(), None);
    assert_eq!(step(&mut switcher, 3, false), Some(2));
}

#[test]
fn with_no_window_focused_the_first_step_goes_to_the_latest_used() {
    let mut switcher = used(3);
    switcher.step(None, false, |_| true);
    assert_eq!(switcher.chosen(), Some(3));
}

#[test]
fn a_window_that_closes_leaves_the_row_and_the_choice_stays_or_passes_on() {
    let mut switcher = used(4);
    step(&mut switcher, 4, false);
    step(&mut switcher, 4, false);
    switcher.closed(3);
    assert_eq!(switcher.chosen(), Some(2), "one before it");
    switcher.closed(2);
    assert_eq!(switcher.chosen(), Some(1), "the chosen one");
    switcher.closed(1);
    assert_eq!(switcher.chosen(), Some(4), "round the end");
    switcher.closed(4);
    assert_eq!((switcher.chosen(), switcher.active()), (None, true));
    assert_eq!(switcher.end(), None);
}

#[test]
fn a_row_of_some_leaves_the_others_out() {
    let mut switcher = used(4);
    switcher.step(Some(4), false, |w| w % 2 == 0);
    assert_eq!(switcher.chosen(), Some(2));
    assert_eq!(step(&mut switcher, 4, false), Some(4));
}

#[test]
fn with_no_window_nothing_begins() {
    let mut switcher = Switcher::<u32>::default();
    switcher.step(None, false, |_| true);
    assert!(!switcher.active());
}

#[test]
fn a_window_never_used_comes_last() {
    let mut switcher = used(2);
    switcher.opened(3);
    assert_eq!(step(&mut switcher, 2, true), Some(3));
}
