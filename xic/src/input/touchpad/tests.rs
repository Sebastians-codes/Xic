use super::*;

mod gestures;

/// 100 by 62.5 mm, 40 units to the mm.
fn pad() -> Touchpad {
    Touchpad::new(Geometry {
        min: [0, 0],
        max: [4000, 2500],
        resolution: [40, 40],
    })
}

/// Feeds a touchpad frame by frame, a frame each 10 ms.
struct Feed {
    pad: Touchpad,
    time: Duration,
    typing: bool,
    pending: Vec<Raw>,
}

impl Feed {
    fn new() -> Self {
        Feed {
            pad: pad(),
            time: Duration::from_secs(1),
            typing: false,
            pending: Vec::new(),
        }
    }

    fn raw(&mut self, kind: u16, code: u16, value: i32) -> &mut Self {
        self.pending.push(Raw {
            time: self.time,
            kind,
            code,
            value,
        });
        self
    }

    fn down(&mut self, slot: i32, id: i32, [x, y]: [i32; 2]) -> &mut Self {
        self.raw(EV_ABS, ABS_MT_SLOT, slot)
            .raw(EV_ABS, ABS_MT_TRACKING_ID, id)
            .raw(EV_ABS, ABS_MT_POSITION_X, x)
            .raw(EV_ABS, ABS_MT_POSITION_Y, y)
    }

    fn to(&mut self, slot: i32, [x, y]: [i32; 2]) -> &mut Self {
        self.raw(EV_ABS, ABS_MT_SLOT, slot)
            .raw(EV_ABS, ABS_MT_POSITION_X, x)
            .raw(EV_ABS, ABS_MT_POSITION_Y, y)
    }

    fn up(&mut self, slot: i32) -> &mut Self {
        self.raw(EV_ABS, ABS_MT_SLOT, slot)
            .raw(EV_ABS, ABS_MT_TRACKING_ID, -1)
    }

    fn tool(&mut self, fingers: u16, on: bool) -> &mut Self {
        let codes = [BTN_TOOL_FINGER, BTN_TOOL_DOUBLETAP, BTN_TOOL_TRIPLETAP];
        let code = codes[fingers as usize - 1];
        self.raw(EV_KEY, code, i32::from(on))
    }

    fn click(&mut self, pressed: bool) -> &mut Self {
        self.raw(EV_KEY, BTN_LEFT, i32::from(pressed))
    }

    /// Ends the frame; what came of it.
    fn frame(&mut self) -> Vec<Out> {
        for raw in self.pending.drain(..) {
            self.pad.event(&raw);
        }
        let mut out = Vec::new();
        self.pad.frame(self.time, self.typing, &mut out);
        self.time += Duration::from_millis(10);
        out
    }

    fn wait(&mut self, ms: u64) -> &mut Self {
        self.time += Duration::from_millis(ms);
        self
    }
}

fn button(code: u16, pressed: bool) -> Out {
    Out::Button { code, pressed }
}

const MID: [i32; 2] = [2000, 1200];

#[test]
fn one_finger_moves_the_pointer_by_millimetres() {
    let mut f = Feed::new();
    assert_eq!(
        f.down(0, 1, MID).tool(1, true).frame(),
        [],
        "nothing at first touch"
    );
    assert_eq!(f.to(0, [2040, 1180]).frame(), [Out::Motion([1.0, -0.5])]);
    assert_eq!(f.to(0, [2080, 1180]).frame(), [Out::Motion([1.0, 0.0])]);
    assert_eq!(f.frame(), [], "still");
}

#[test]
fn a_tap_clicks_by_how_many_fingers_touched() {
    for (fingers, code) in [(1, BTN_LEFT), (2, BTN_RIGHT), (3, BTN_MIDDLE)] {
        let mut f = Feed::new();
        for finger in 0..fingers {
            f.down(finger, 10 + finger, [1000 + 800 * finger, 1200]);
        }
        f.tool(fingers as u16, true);
        assert_eq!(f.frame(), []);
        assert_eq!(f.frame(), [], "held still, briefly");
        for finger in 0..fingers {
            f.up(finger);
        }
        f.tool(fingers as u16, false);
        assert_eq!(
            f.frame(),
            [button(code, true), button(code, false)],
            "{fingers}"
        );
    }
}

#[test]
fn a_touch_held_too_long_is_no_tap() {
    let mut f = Feed::new();
    f.down(0, 1, MID).tool(1, true).frame();
    f.wait(TAP_TIME.as_millis() as u64);
    assert_eq!(f.up(0).tool(1, false).frame(), []);
}

#[test]
fn a_touch_that_moved_is_no_tap() {
    let mut f = Feed::new();
    f.down(0, 1, MID).tool(1, true).frame();
    f.to(0, [2200, 1200]).frame();
    assert_eq!(f.up(0).tool(1, false).frame(), []);
}

#[test]
fn two_fingers_moving_together_scroll_and_move_nothing() {
    let mut f = Feed::new();
    f.down(0, 1, [1500, 1000])
        .down(1, 2, [2500, 1000])
        .tool(2, true)
        .frame();
    let out = f.to(0, [1500, 1080]).to(1, [2500, 1080]).frame();
    assert_eq!(out, [Out::Scroll([0.0, 2.0])]);
}

#[test]
fn a_click_of_the_pad_is_left_with_one_finger_and_right_with_two() {
    let mut f = Feed::new();
    f.down(0, 1, MID).tool(1, true).frame();
    assert_eq!(f.click(true).frame(), [button(BTN_LEFT, true)]);
    assert_eq!(f.click(false).frame(), [button(BTN_LEFT, false)]);
    assert_eq!(f.up(0).tool(1, false).frame(), [], "a click is no tap");
    f.down(0, 2, [1500, 1000])
        .down(1, 3, [2500, 1000])
        .tool(2, true)
        .frame();
    assert_eq!(f.click(true).frame(), [button(BTN_RIGHT, true)]);
    // A finger lifted while it is down changes nothing of which it was.
    f.up(1).tool(2, false).tool(1, true).frame();
    assert_eq!(f.click(false).frame(), [button(BTN_RIGHT, false)]);
}

#[test]
fn a_finger_dragging_while_another_holds_the_pad_down_moves_the_pointer() {
    let mut f = Feed::new();
    f.down(0, 1, [1000, 2300]).tool(1, true).frame();
    f.click(true).frame();
    f.down(1, 2, MID).tool(1, false).tool(2, true).frame();
    let out = f.to(1, [2120, 1200]).frame();
    assert_eq!(out, [Out::Motion([3.0, 0.0])]);
}

#[test]
fn a_touch_begun_while_typing_is_ignored_until_lifted() {
    let mut f = Feed::new();
    f.typing = true;
    f.down(0, 1, MID).tool(1, true).frame();
    f.typing = false;
    assert_eq!(f.to(0, [2400, 1200]).frame(), []);
    assert_eq!(f.up(0).tool(1, false).frame(), [], "and no tap");
    assert_eq!(f.down(0, 2, MID).tool(1, true).frame(), []);
    assert_eq!(f.to(0, [2040, 1200]).frame(), [Out::Motion([1.0, 0.0])]);
}

#[test]
fn a_touch_from_before_the_typing_keeps_moving() {
    let mut f = Feed::new();
    f.down(0, 1, MID).tool(1, true).frame();
    f.typing = true;
    assert_eq!(f.to(0, [2040, 1200]).frame(), [Out::Motion([1.0, 0.0])]);
}

#[test]
fn a_palm_is_ignored() {
    let mut f = Feed::new();
    f.down(0, 1, MID)
        .raw(EV_ABS, ABS_MT_TOOL_TYPE, MT_TOOL_PALM)
        .tool(1, true)
        .frame();
    assert_eq!(f.to(0, [2400, 1200]).frame(), []);
    assert_eq!(f.up(0).tool(1, false).frame(), []);
}

#[test]
fn a_touch_at_the_edge_counts_once_it_comes_in() {
    let mut f = Feed::new();
    f.down(0, 1, [40, 1200]).tool(1, true).frame();
    assert_eq!(f.to(0, [80, 1300]).frame(), [], "still at the edge");
    assert_eq!(f.to(0, [400, 1300]).frame(), [], "came in: from here on");
    assert_eq!(f.to(0, [440, 1300]).frame(), [Out::Motion([1.0, 0.0])]);
    assert_eq!(f.up(0).tool(1, false).frame(), [], "no tap");
}

#[test]
fn a_touch_lifted_and_another_put_down_does_not_jump() {
    let mut f = Feed::new();
    f.down(0, 1, MID).tool(1, true).frame();
    f.up(0).frame();
    assert_eq!(f.down(0, 2, [3000, 400]).frame(), []);
}

#[test]
fn without_a_resolution_the_pad_is_taken_to_be_a_hundred_millimetres_wide() {
    let mut pad = Touchpad::new(Geometry {
        min: [0, 0],
        max: [1000, 600],
        resolution: [0, 0],
    });
    let mut out = Vec::new();
    let t = Duration::from_secs(1);
    for (code, value) in [
        (ABS_MT_TRACKING_ID, 1),
        (ABS_MT_POSITION_X, 500),
        (ABS_MT_POSITION_Y, 300),
    ] {
        pad.event(&Raw {
            time: t,
            kind: EV_ABS,
            code,
            value,
        });
    }
    pad.frame(t, false, &mut out);
    pad.event(&Raw {
        time: t,
        kind: EV_ABS,
        code: ABS_MT_POSITION_X,
        value: 510,
    });
    pad.frame(t, false, &mut out);
    assert_eq!(out, [Out::Motion([1.0, 0.0])]);
}

#[test]
fn a_scroll_ends_once_as_a_finger_lifts_and_a_still_one_goes_on() {
    let mut feed = Feed::new();
    feed.down(0, 1, [1000, 1000])
        .down(1, 2, [1800, 1000])
        .frame();
    let scroll = |out: &[Out]| matches!(out, [Out::Scroll(_)]);
    assert!(scroll(
        &feed.to(0, [1000, 1200]).to(1, [1800, 1200]).frame()
    ));
    assert_eq!(feed.frame(), [], "they rest");
    assert!(scroll(
        &feed.to(0, [1000, 1300]).to(1, [1800, 1300]).frame()
    ));
    assert_eq!(feed.up(1).frame(), [Out::ScrollEnd]);
    assert_eq!(feed.up(0).frame(), []);
}

#[test]
fn a_scroll_ends_as_a_third_finger_joins_or_the_pad_is_pressed() {
    for third in [true, false] {
        let mut feed = Feed::new();
        feed.down(0, 1, [1000, 1000])
            .down(1, 2, [1800, 1000])
            .frame();
        feed.to(0, [1000, 1200]).to(1, [1800, 1200]).frame();
        let out = match third {
            true => feed.down(2, 3, [2600, 1200]).frame(),
            false => feed.click(true).frame(),
        };
        assert!(out.contains(&Out::ScrollEnd), "{out:?}");
    }
}

#[test]
fn what_never_scrolled_has_no_end() {
    let mut feed = Feed::new();
    let mut out = feed.down(0, 1, [1000, 1000]).frame();
    out.extend(feed.to(0, [1100, 1000]).frame());
    out.extend(feed.down(1, 2, [1800, 1000]).frame());
    out.extend(feed.up(0).up(1).frame());
    assert!(!out.contains(&Out::ScrollEnd), "{out:?}");
}
