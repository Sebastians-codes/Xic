use layout::{Action, Config, Effect, Layout, MonitorId, MonitorInfo, MonitorKey};

use super::*;
use crate::server::ClientId;
use crate::shell::XdgId;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A layout with one monitor.
fn laid_out() -> (Layout, MonitorId) {
    let mut layout = Layout::new(Config::default());
    let rect = Rect::new(0, 0, 1000, 600);
    let id = MonitorId::new("make", "model", "0");
    let monitor = MonitorInfo {
        id: id.clone(),
        connector: "x".to_owned(),
        rect,
        work: rect,
    };
    let connect = Action::ConnectMonitor(monitor);
    layout.apply(connect, Duration::ZERO, &mut Vec::new());
    (layout, id)
}

/// Windows with names of their own, from a layout that opened them.
fn windows<const N: usize>() -> [WindowId; N] {
    let (mut layout, _) = laid_out();
    let mut effects = Vec::new();
    std::array::from_fn(|_| {
        effects.clear();
        layout.apply(Action::OpenWindow, Duration::ZERO, &mut effects);
        let opened = effects.iter().find_map(|e| match e {
            Effect::Opened(w) => Some(*w),
            _ => None,
        });
        opened.unwrap()
    })
}

fn client_window() -> WindowRef {
    WindowRef {
        client: ClientId::made(1),
        xdg: XdgId::made(1),
    }
}

fn fades() -> Fades {
    Fades::new(ms(200))
}

const RECT: Rect = Rect::new(10, 20, 300, 200);

/// Where a window closed: any monitor's key will do.
fn place() -> (Rect, bool, bool, MonitorKey) {
    let (layout, id) = laid_out();
    (RECT, false, false, layout.monitor_key(&id).unwrap())
}

#[test]
fn an_opening_window_grows_in_and_then_is_whole() {
    let [w] = windows();
    let mut fades = fades();
    fades.open(w, ms(1000));
    assert_eq!(fades.opening(w, ms(1000)), Some(0.0));
    let steps: Vec<f32> = (0..=200)
        .step_by(20)
        .map(|t| fades.opening(w, ms(1000 + t)).unwrap())
        .collect();
    assert!(steps.windows(2).all(|p| p[0] < p[1]), "{steps:?}");
    assert_eq!(steps.last(), Some(&1.0));
    assert!(steps[2] > 0.4, "fast at first: {steps:?}");
    let mut done = Vec::new();
    fades.settle(ms(1199), &mut done);
    assert!(fades.active());
    fades.settle(ms(1200), &mut done);
    assert!(!fades.active() && done.is_empty());
    assert_eq!(fades.opening(w, ms(1200)), None);
}

#[test]
fn a_closing_window_shrinks_out_and_is_let_go_when_done() {
    let [w] = windows();
    let window = client_window();
    let mut fades = fades();
    fades.close(w, Gone::Client(window), place(), 0.0, ms(0));
    let shown = |fades: &Fades, at: u64| fades.closing(ms(at)).map(|c| c.1).next();
    assert_eq!(shown(&fades, 0), Some(1.0));
    let mid = shown(&fades, 100).unwrap();
    assert!(0.0 < mid && mid < 0.5, "{mid}");
    let mut done = Vec::new();
    fades.settle(ms(150), &mut done);
    assert!(done.is_empty());
    fades.settle(ms(200), &mut done);
    assert_eq!(done, [window]);
    assert!(!fades.active());
}

#[test]
fn closing_while_opening_goes_from_as_far_as_it_got() {
    let [w] = windows();
    let mut fades = fades();
    fades.open(w, ms(0));
    let got = fades.opening(w, ms(30)).unwrap();
    fades.close(
        w,
        Gone::Demo {
            colour: 0,
            number: 1,
        },
        place(),
        0.0,
        ms(30),
    );
    assert_eq!(fades.opening(w, ms(30)), None);
    let (closing, shown) = fades.closing(ms(30)).next().unwrap();
    assert_eq!(shown, got, "no jump");
    assert_eq!(closing.rect, RECT);
}

#[test]
fn a_new_change_of_others_leaves_each_fade_its_own_time() {
    let [a, b] = windows();
    let mut fades = fades();
    fades.open(a, ms(0));
    fades.open(b, ms(100));
    let mut done = Vec::new();
    fades.settle(ms(200), &mut done);
    assert_eq!(fades.opening(a, ms(200)), None);
    assert!(fades.opening(b, ms(200)).unwrap() < 1.0);
}

#[test]
fn clearing_ends_everything_and_lets_every_kept_window_go() {
    let [a, b] = windows();
    let window = client_window();
    let mut fades = fades();
    fades.open(a, ms(0));
    fades.close(b, Gone::Client(window), place(), 0.0, ms(0));
    let mut done = Vec::new();
    fades.clear(&mut done);
    assert_eq!(done, [window]);
    assert!(!fades.active());
}

#[test]
fn no_duration_means_whole_at_once() {
    let [w] = windows();
    let mut fades = Fades::new(Duration::ZERO);
    fades.open(w, ms(5));
    assert_eq!(fades.opening(w, ms(5)), Some(1.0));
}

#[test]
fn the_look_grows_from_nine_tenths_and_from_clear() {
    assert_eq!(look(0.0), (0.9, 0.0));
    assert_eq!(look(1.0), (1.0, 1.0));
    assert_eq!(look(2.0), (1.0, 1.0));
}

#[test]
fn the_focus_glides_from_a_window_to_another_and_leaves_nothing_behind() {
    let [a, b] = windows();
    let mut fades = fades();
    // At rest all or nothing.
    assert_eq!(
        (fades.lit(a, true, ms(0)), fades.lit(b, false, ms(0))),
        (1.0, 0.0)
    );
    fades.refocus(Some(a), Some(b), ms(1000));
    assert!(fades.active());
    let (left, come) = (fades.lit(a, false, ms(1000)), fades.lit(b, true, ms(1000)));
    assert_eq!((left, come), (1.0, 0.0));
    let (left, come) = (fades.lit(a, false, ms(1050)), fades.lit(b, true, ms(1050)));
    assert!(left > 0.0 && left < 1.0 && (left + come - 1.0).abs() < 1e-6);
    // Back before it arrived: from where it is.
    fades.refocus(Some(b), Some(a), ms(1050));
    assert_eq!(fades.lit(a, true, ms(1050)), left);
    fades.settle(ms(1199), &mut Vec::new());
    assert!(fades.active());
    fades.settle(ms(1200), &mut Vec::new());
    assert!(!fades.active());
    assert_eq!(fades.lit(a, true, ms(1200)), 1.0);
}

#[test]
fn the_focus_switches_at_once_where_it_takes_no_time() {
    let [a, b] = windows();
    let mut fades = fades();
    fades.focus = Duration::ZERO;
    fades.refocus(Some(a), Some(b), ms(10));
    assert!(!fades.active());
    assert_eq!(fades.lit(b, true, ms(10)), 1.0);
}

#[test]
fn colours_turn_in_the_time_they_are_given_and_slowly_at_both_ends() {
    let mut fades = Fades {
        colours: Duration::from_millis(1000),
        ..Fades::default()
    };
    let old = Look {
        focus_ring: 0x00_0000,
        focus_ring_end: 0x00_0000,
        ..Look::default()
    };
    let new = Look {
        focus_ring: 0xc8_c8c8,
        focus_ring_end: 0xc8_0000,
        ..old
    };
    let at = |ms| Duration::from_secs(9) + Duration::from_millis(ms);
    fades.retint(&old, &new, at(0));
    let red = |fades: &Fades, ms| fades.tinted(new, at(ms)).focus_ring >> 16;
    // 200 of the way along half a wave: 0, 29, 100, 171, 200.
    let way = [0, 250, 500, 750, 1000].map(|ms| red(&fades, ms));
    assert_eq!(way, [0, 29, 100, 171, 200]);
    assert_eq!(fades.tinted(new, at(500)).focus_ring_end, 0x64_0000);
    fades.settle(at(999), &mut Vec::new());
    assert!(fades.active());
    fades.settle(at(1000), &mut Vec::new());
    assert!(!fades.active());
    fades.colours = Duration::ZERO;
    fades.retint(&old, &new, at(2000));
    assert!(!fades.active(), "at once");
}

#[test]
fn a_ring_told_again_goes_on_turning_as_it_was() {
    let mut fades = Fades::default();
    let ring = |connector: &str, colour| Ring {
        connector: connector.to_owned(),
        colours: Colours {
            from: colour,
            middle: None,
            end: colour,
        },
    };
    let look = Look {
        focus_ring: 0,
        focus_ring_end: 0,
        ..Look::default()
    };
    let (at, long) = (Duration::from_millis, Duration::from_millis(1000));
    fades.set_rings(vec![ring("a", 0xc8_0000)], look, (at(0), long));
    // The other one's colours come halfway into it, to take half as long.
    let both = vec![ring("a", 0xc8_0000), ring("b", 0x00_c800)];
    fades.set_rings(both, look, (at(500), long / 2));
    let shown = |fades: &Fades, c, ms| fades.look_on(look, c, at(ms)).focus_ring;
    let a = [500, 750, 1000].map(|ms| shown(&fades, "a", ms) >> 16);
    assert_eq!(a, [100, 171, 200]);
    let b = [500, 750, 1000].map(|ms| shown(&fades, "b", ms) >> 8);
    assert_eq!(b, [0, 100, 200]);
    assert_eq!(shown(&fades, "c", 700), 0, "one without colours of its own");
    fades.settle(at(1000), &mut Vec::new());
    assert!(!fades.active());
    assert_eq!(shown(&fades, "a", 5000), 0xc8_0000);
    fades.set_rings(vec![ring("a", 1)], look, (at(6000), Duration::ZERO));
    assert!(!fades.active(), "at once");
}

#[test]
fn a_ring_gets_a_middle_from_what_lay_there_and_loses_it_to_that() {
    let mut fades = Fades::default();
    let ring = |from, middle, end| Ring {
        connector: "a".to_owned(),
        colours: Colours { from, middle, end },
    };
    let (at, long) = (Duration::from_millis, Duration::from_millis(1000));
    let [two, three] = [
        ring(0, None, 0xc8_0000),
        ring(0, Some(0x00_00c8), 0xc8_0000),
    ];
    let look = Look::default();
    let middle = |fades: &Fades, ms| fades.look_on(look, "a", at(ms)).focus_ring_middle;
    fades.set_rings(vec![two.clone()], look, (at(0), Duration::ZERO));
    assert_eq!(middle(&fades, 0), None);
    fades.set_rings(vec![three], look, (at(0), long));
    let way = [0, 500, 1000].map(|ms| middle(&fades, ms));
    assert_eq!(way, [Some(0x64_0000), Some(0x32_0064), Some(0x00_00c8)]);
    fades.settle(at(1000), &mut Vec::new());
    fades.set_rings(vec![two], look, (at(1000), long));
    assert_eq!(middle(&fades, 2000), Some(0x64_0000));
    fades.settle(at(2000), &mut Vec::new());
    assert_eq!(middle(&fades, 2000), None);
}
