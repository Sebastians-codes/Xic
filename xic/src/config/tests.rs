use super::*;
use crate::render::scale;

#[test]
fn accepts_the_configured_monitors_by_their_identity() {
    for ((make, model, serial), given) in SCALES {
        let id = MonitorId::new(make, model, serial);
        assert!((scale::ONE..=scale::MOST).contains(&given), "{model}");
        assert_eq!(super::scale(&id), Some(given));
    }
}

#[test]
fn rejects_a_scale_for_a_monitor_the_config_does_not_name() {
    assert_eq!(super::scale(&MonitorId::new("a", "b", "c")), None);
}
