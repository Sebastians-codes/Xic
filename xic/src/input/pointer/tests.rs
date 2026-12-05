use super::*;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// Moves `count` times by `step` counts each `every` ms apart; the total
/// accelerated distance along x.
fn travel(accel: &mut Accel, step: f64, every: u64, count: u64) -> f64 {
    (1..=count)
        .map(|i| accel.motion([step, 0.0], ms(i * every))[0])
        .sum()
}

#[test]
fn slow_motion_is_not_accelerated() {
    let mut accel = Accel::new(0.0);
    let moved = travel(&mut accel, 1.0, 8, 50);
    assert!((moved - 50.0).abs() < 1e-9, "{moved}");
}

#[test]
fn faster_motion_goes_further_than_it_moved_up_to_a_limit() {
    let mut slow = Accel::new(0.0);
    let mut fast = Accel::new(0.0);
    let mut flung = Accel::new(0.0);
    let (a, b, c) = (
        travel(&mut slow, 1.0, 1, 100) / 100.0,
        travel(&mut fast, 4.0, 1, 100) / 400.0,
        travel(&mut flung, 40.0, 1, 100) / 4000.0,
    );
    assert!(a < b && b <= c, "{a} {b} {c}");
    assert!(c <= MOST + 1e-9, "{c}");
}

#[test]
fn a_pause_starts_slow_again() {
    let mut accel = Accel::new(0.0);
    travel(&mut accel, 20.0, 1, 50);
    let after = accel.motion([1.0, 0.0], ms(5000))[0];
    assert!((after - 1.0).abs() < 1e-9, "{after}");
}

#[test]
fn speed_scales_every_motion() {
    let mut normal = Accel::new(0.0);
    let mut quick = Accel::new(0.5);
    let mut slow = Accel::new(-0.5);
    let n = travel(&mut normal, 1.0, 8, 10);
    assert!(travel(&mut quick, 1.0, 8, 10) > n && travel(&mut slow, 1.0, 8, 10) < n);
}

#[test]
fn diagonal_motion_keeps_its_direction() {
    let mut accel = Accel::new(0.0);
    let mut last = [0.0; 2];
    for i in 1..20 {
        last = accel.motion([6.0, 3.0], ms(i));
    }
    assert!((last[0] / last[1] - 2.0).abs() < 1e-9, "{last:?}");
}

#[test]
fn the_pointer_stays_on_the_monitor_and_keeps_what_is_left_of_a_pixel() {
    let mut place = Place::default();
    place.set_size(Size { w: 100, h: 50 });
    assert_eq!(place.at(), Point { x: 50, y: 25 }, "starts in the middle");
    assert_eq!(place.move_by([0.4, 0.0]), None);
    assert_eq!(place.move_by([0.4, 0.0]), None);
    assert_eq!(place.move_by([0.4, 0.0]), Some(Point { x: 51, y: 25 }));
    assert_eq!(
        place.move_by([-1000.0, 1000.0]),
        Some(Point { x: 0, y: 49 })
    );
    assert_eq!(place.move_by([-5.0, 5.0]), None, "against the edge");
    place.set_size(Size { w: 40, h: 40 });
    assert_eq!(
        place.at(),
        Point { x: 0, y: 39 },
        "a smaller monitor holds it"
    );
}

#[test]
fn the_pointer_follows_where_it_was_put() {
    let mut place = Place::default();
    place.set_size(Size { w: 100, h: 100 });
    place.put(Point { x: 10, y: 20 });
    assert_eq!(place.move_by([1.0, 1.0]), Some(Point { x: 11, y: 21 }));
}
