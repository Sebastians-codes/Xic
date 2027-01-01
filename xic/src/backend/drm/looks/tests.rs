use super::*;
use crate::backend::drm::uapi::ModeInfo;

fn given_up(connector: u32) -> GivenUp {
    let mut all = GivenUp::default();
    all.give_up(connector);
    all
}

fn connector(id: u32, connected: bool, modes: usize) -> Connector {
    Connector {
        id,
        kind: (10, id),
        connected,
        modes: vec![ModeInfo::default(); modes],
        crtcs: 1,
        crtc: 0,
    }
}

#[test]
fn accepts_a_probe_after_a_message_and_an_absence() {
    assert!(Why::Message.probes());
    assert!(Why::Back.probes());
}

#[test]
fn rejects_a_probe_where_only_what_is_wanted_changed() {
    assert!(!Why::Wanted.probes());
}

#[test]
fn accepts_a_new_try_for_a_given_up_display_that_stays_connected() {
    let mut all = given_up(7);
    all.looked(&[7]);
    assert!(all.holds(7));
    assert!(all.may_try(7));
    all.let_back(7);
    assert!(!all.holds(7));
}

#[test]
fn one_seen_disconnected_and_then_connected_is_not_held() {
    let mut all = given_up(7);
    all.looked(&[]);
    all.looked(&[7]);
    assert!(!all.holds(7));
}

#[test]
fn rejects_a_try_without_end() {
    let mut all = given_up(7);
    for _ in 0..AGAIN {
        assert!(all.may_try(7));
        all.let_back(7);
        all.give_up(7);
        all.looked(&[7]);
    }
    assert!(all.holds(7));
    assert!(!all.may_try(7));
}

#[test]
fn one_seen_unplugged_is_forgotten_with_its_tries() {
    let mut all = given_up(7);
    for _ in 0..AGAIN {
        all.let_back(7);
        all.give_up(7);
    }
    all.looked(&[]);
    assert!(!all.holds(7));
    all.give_up(7);
    assert!(all.may_try(7));
}

#[test]
fn only_a_given_up_display_is_one_to_try_again() {
    let mut all = given_up(7);
    assert!(!all.may_try(8));
    all.let_back(7);
    assert!(!all.may_try(7));
}

#[test]
fn a_look_is_told_connector_by_connector() {
    let all = [
        connector(1, true, 2),
        connector(2, false, 0),
        connector(3, true, 0),
        connector(4, true, 1),
    ];
    assert_eq!(
        said(&all, &given_up(4)),
        "DP-1 connected; DP-2 not connected; DP-3 connected with no modes; \
         DP-4 connected, given up"
    );
}
