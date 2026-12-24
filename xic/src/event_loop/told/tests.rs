use super::*;

/// How long after a refresh its clients may take, at `millihertz`, before it
/// is known how long pictures take.
fn patience(millihertz: i32) -> Duration {
    let period = period(millihertz);
    period.saturating_sub(drawing::Drawing::default().kept(0, period))
}

#[test]
fn accepts_most_of_a_slow_refresh_for_clients_to_draw_in() {
    let at_60 = patience(60_000);
    assert!(at_60 > Duration::from_millis(11) && at_60 < Duration::from_micros(11_200));
    // What is left still makes a picture.
    let at_165 = patience(165_000);
    assert!(at_165 > Duration::from_millis(2) && at_165 < Duration::from_micros(2_100));
}

#[test]
fn rejects_a_wait_where_a_refresh_is_all_picture() {
    assert_eq!(patience(250_000), Duration::ZERO);
    assert_eq!(patience(500_000), Duration::ZERO);
}
