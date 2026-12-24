//! Scripted swipes and pinches.

use super::*;

/// Puts `fingers` down side by side, 12 mm apart, from `x`, `y`.
fn hand(feed: &mut Feed, fingers: i32, [x, y]: [i32; 2]) {
    for i in 0..fingers {
        feed.down(i, 10 + i, [x + 480 * i, y]);
    }
    if fingers <= 3 {
        feed.tool(fingers as u16, true);
    }
}

/// Moves a hand put down at `x`, `y` by `dx`, `dy` units in all, in one frame.
fn slide(feed: &mut Feed, fingers: i32, [x, y]: [i32; 2], [dx, dy]: [i32; 2]) -> Vec<Out> {
    for i in 0..fingers {
        feed.to(i, [x + 480 * i + dx, y + dy]);
    }
    feed.frame()
}

fn lift(feed: &mut Feed, fingers: i32) -> Vec<Out> {
    let mut all = Vec::new();
    for i in 0..fingers {
        // The pad says how many stay, in the same frame.
        feed.up(i).tool((fingers - i) as u16, false);
        if i + 1 < fingers {
            feed.tool((fingers - i - 1) as u16, true);
        }
        all.extend(feed.frame());
    }
    all
}

const LEFT: [i32; 2] = [1000, 1200];

fn gestures(out: &[Out]) -> Vec<Gesture> {
    let found = out.iter().filter_map(|o| match o {
        Out::Gesture(g) => Some(*g),
        _ => None,
    });
    found.collect()
}

/// Three fingers `step` units a frame for `frames`; everything that came out.
fn swipe(feed: &mut Feed, frames: i32, [sx, sy]: [i32; 2]) -> Vec<Out> {
    hand(feed, 3, LEFT);
    let mut all = feed.frame();
    for n in 1..=frames {
        all.extend(slide(feed, 3, LEFT, [sx * n, sy * n]));
    }
    all
}

fn velocity_of(out: &[Out]) -> [f64; 2] {
    let end = gestures(out).into_iter().find_map(|g| match g {
        Gesture::SwipeEnd { velocity, .. } => Some(velocity),
        _ => None,
    });
    end.expect("the swipe ended")
}

#[test]
fn three_fingers_swipe_once_past_the_threshold() {
    let mut feed = Feed::new();
    hand(&mut feed, 3, LEFT);
    assert_eq!(feed.frame(), []);
    // 2 mm is a tap's wobble still.
    assert_eq!(slide(&mut feed, 3, LEFT, [80, 0]), []);
    let begun = slide(&mut feed, 3, LEFT, [160, 0]);
    let toward = [4.0, 0.0];
    assert_eq!(
        gestures(&begun),
        [Gesture::SwipeBegin { fingers: 3, toward }]
    );
    let on = slide(&mut feed, 3, LEFT, [200, 40]);
    assert_eq!(on, [Out::Gesture(Gesture::SwipeUpdate([1.0, 1.0]))]);
}

#[test]
fn a_slow_swipe_ends_slow_and_a_flick_fast() {
    for (step, speed) in [(8, 20.0), (80, 200.0)] {
        let mut feed = Feed::new();
        swipe(&mut feed, 30, [step, 0]);
        let out = lift(&mut feed, 3);
        let [x, y] = velocity_of(&out);
        assert!((x - speed).abs() < 1.0 && y == 0.0, "{x} {y} for {speed}");
        assert_eq!(
            gestures(&out).len(),
            1,
            "one end, and nothing after: {out:?}"
        );
    }
}

#[test]
fn a_finger_that_rested_before_lifting_throws_nothing() {
    let mut feed = Feed::new();
    swipe(&mut feed, 10, [80, 0]);
    feed.wait(200);
    assert_eq!(velocity_of(&lift(&mut feed, 3)), [0.0, 0.0]);
}

#[test]
fn a_reversal_ends_with_the_speed_back() {
    let mut feed = Feed::new();
    swipe(&mut feed, 15, [40, 0]);
    for n in (0..15).rev() {
        slide(&mut feed, 3, LEFT, [40 * n, 0]);
    }
    let [x, _] = velocity_of(&lift(&mut feed, 3));
    assert!((x + 100.0).abs() < 1.0, "{x}");
}

#[test]
fn a_third_finger_added_late_makes_it_a_swipe_without_a_jump() {
    let mut feed = Feed::new();
    hand(&mut feed, 2, LEFT);
    feed.frame();
    slide(&mut feed, 2, LEFT, [0, 40]);
    feed.down(2, 12, [1960, 1240]).tool(2, false).tool(3, true);
    assert_eq!(feed.frame(), [Out::ScrollEnd]);
    let out = slide(&mut feed, 3, LEFT, [0, 200]);
    let toward = [0.0, 4.0];
    assert_eq!(
        out,
        [Out::Gesture(Gesture::SwipeBegin { fingers: 3, toward })]
    );
}

#[test]
fn fingers_left_after_a_swipe_neither_scroll_nor_point() {
    let mut feed = Feed::new();
    swipe(&mut feed, 10, [80, 0]);
    feed.up(2).tool(3, false).tool(2, true);
    feed.frame();
    assert_eq!(slide(&mut feed, 2, LEFT, [900, 400]), []);
    feed.up(1).tool(2, false).tool(1, true);
    feed.frame();
    assert_eq!(slide(&mut feed, 1, LEFT, [960, 500]), []);
    feed.up(0).tool(1, false);
    feed.frame();
    feed.down(0, 20, MID);
    feed.frame();
    feed.to(0, [2040, 1200]);
    assert_eq!(
        feed.frame(),
        [Out::Motion([1.0, 0.0])],
        "a new touch points"
    );
}

#[test]
fn a_palm_is_not_a_third_finger() {
    let mut feed = Feed::new();
    hand(&mut feed, 2, LEFT);
    feed.down(2, 30, [3000, 2000])
        .raw(EV_ABS, ABS_MT_TOOL_TYPE, MT_TOOL_PALM)
        .tool(2, false)
        .tool(3, true);
    feed.frame();
    let out = slide(&mut feed, 2, LEFT, [0, 200]);
    assert_eq!(out, [Out::Scroll([0.0, 5.0])]);
}

#[test]
fn three_fingers_on_a_pad_following_two_still_swipe() {
    let mut feed = Feed::new();
    hand(&mut feed, 2, LEFT);
    feed.tool(2, false).tool(3, true);
    feed.frame();
    let out = slide(&mut feed, 2, LEFT, [200, 0]);
    let toward = [5.0, 0.0];
    assert_eq!(
        out,
        [Out::Gesture(Gesture::SwipeBegin { fingers: 3, toward })]
    );
}

#[test]
fn pressing_the_pad_cancels_a_swipe() {
    let mut feed = Feed::new();
    swipe(&mut feed, 10, [80, 0]);
    feed.click(true);
    let out = feed.frame();
    let cancelled = Gesture::SwipeEnd {
        velocity: [0.0, 0.0],
        cancelled: true,
    };
    assert!(gestures(&out).contains(&cancelled), "{out:?}");
}

/// Two fingers 20 mm apart, then `frames` frames moving `left` and `right`
/// units each.
fn two(feed: &mut Feed, frames: i32, left: [i32; 2], right: [i32; 2]) -> Vec<Out> {
    feed.down(0, 1, [1600, 1200]).down(1, 2, [2400, 1200]);
    feed.tool(2, true);
    let mut all = feed.frame();
    for n in 1..=frames {
        feed.to(0, [1600 + left[0] * n, 1200 + left[1] * n]);
        feed.to(1, [2400 + right[0] * n, 1200 + right[1] * n]);
        all.extend(feed.frame());
    }
    all
}

#[test]
fn two_fingers_moving_apart_pinch_and_do_not_scroll() {
    let mut feed = Feed::new();
    let out = two(&mut feed, 10, [-40, 0], [40, 0]);
    assert!(out.iter().all(|o| matches!(o, Out::Gesture(_))), "{out:?}");
    let found = gestures(&out);
    assert_eq!(found[0], Gesture::PinchBegin);
    let Some(&Gesture::PinchUpdate {
        scale,
        rotation,
        delta,
    }) = found.last()
    else {
        panic!("{found:?}");
    };
    // Begun past 4 mm of spread, at 26 mm; now 40 mm.
    assert!((scale - 40.0 / 26.0).abs() < 1e-9, "{scale}");
    assert_eq!((rotation, delta), (0.0, [0.0, 0.0]));
    assert_eq!(
        gestures(&lift(&mut feed, 2)),
        [Gesture::PinchEnd { cancelled: false }]
    );
}

#[test]
fn a_pinch_that_turns_says_by_how_much() {
    let mut feed = Feed::new();
    two(&mut feed, 6, [-40, 0], [40, 0]);
    // Clockwise on the pad: the left finger up, the right one down.
    feed.to(0, [1360, 880]).to(1, [2640, 1520]);
    let turned = gestures(&feed.frame());
    let Some(&Gesture::PinchUpdate { rotation, .. }) = turned.last() else {
        panic!("{turned:?}");
    };
    assert!(
        (rotation - 0.5_f64.atan().to_degrees()).abs() < 1e-9,
        "{rotation}"
    );
}

#[test]
fn two_fingers_moving_together_only_scroll_even_when_they_spread_later() {
    let mut feed = Feed::new();
    let out = two(&mut feed, 10, [0, 40], [0, 40]);
    assert_eq!(out, vec![Out::Scroll([0.0, 1.0]); 10]);
    feed.to(0, [1000, 1600]).to(1, [3000, 1600]);
    assert_eq!(gestures(&feed.frame()), []);
}

#[test]
fn a_quick_three_finger_touch_is_still_a_middle_click() {
    let mut feed = Feed::new();
    hand(&mut feed, 3, LEFT);
    feed.frame();
    slide(&mut feed, 3, LEFT, [40, 0]);
    let out = lift(&mut feed, 3);
    assert_eq!(out, [button(BTN_MIDDLE, true), button(BTN_MIDDLE, false)]);
}

#[test]
fn a_resting_fingers_jitter_does_not_stop_the_others_scroll() {
    let mut feed = Feed::new();
    hand(&mut feed, 2, [1000, 600]);
    feed.frame();
    let (mut frames, mut scrolled) = (0, 0.0);
    for n in 1..=100 {
        let jitter = n % 2;
        feed.to(0, [1000, 600 + n * 10]).to(1, [1480, 600 - jitter]);
        for out in feed.frame() {
            if let Out::Scroll([_, y]) = out {
                (frames, scrolled) = (frames + 1, scrolled + y);
            }
        }
    }
    // Half of 25 mm, give or take the jitter.
    assert_eq!(frames, 100);
    assert!((scrolled - 12.5).abs() < 0.1, "{scrolled}");
}
