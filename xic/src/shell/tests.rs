//! The configure/ack exchange and mapping.

use super::*;
use crate::surface::Surfaces;

fn toplevel() -> (Shell, XdgId) {
    let mut surfaces = Surfaces::default();
    let mut shell = Shell::default();
    let id = shell.create(surfaces.create(), 1, 2, 3).unwrap();
    shell.get_mut(id).unwrap().kind = Kind::Toplevel(Toplevel::default());
    (shell, id)
}

fn acknowledge(shell: &mut Shell, id: XdgId) {
    let serials = &mut shell.get_mut(id).unwrap().serials;
    serials.sent(7);
    assert!(serials.acknowledge(7));
}

/// A commit made now, after all that was acknowledged.
fn commit(shell: &mut Shell, id: XdgId, content: bool) -> Result<Commit, Unconfigured> {
    let acks = shell.get(id).map_or(0, |x| x.serials.acks());
    shell.commit(id, content, acks)
}

#[test]
fn maps_after_the_initial_commit_and_the_ack() {
    let (mut shell, id) = toplevel();
    assert_eq!(commit(&mut shell, id, false), Ok(Commit::Configure));
    assert_eq!(commit(&mut shell, id, false), Ok(Commit::Nothing));
    acknowledge(&mut shell, id);
    assert_eq!(commit(&mut shell, id, true), Ok(Commit::Map));
    assert_eq!(commit(&mut shell, id, true), Ok(Commit::Nothing));
}

#[test]
fn refuses_content_before_the_ack() {
    let (mut shell, id) = toplevel();
    assert_eq!(commit(&mut shell, id, true), Err(Unconfigured));
    commit(&mut shell, id, false).unwrap();
    assert_eq!(commit(&mut shell, id, true), Err(Unconfigured));
}

#[test]
fn unmapping_starts_over() {
    let (mut shell, id) = toplevel();
    commit(&mut shell, id, false).unwrap();
    acknowledge(&mut shell, id);
    commit(&mut shell, id, true).unwrap();
    assert_eq!(commit(&mut shell, id, false), Ok(Commit::Unmap));
    assert_eq!(commit(&mut shell, id, true), Err(Unconfigured));
    assert_eq!(commit(&mut shell, id, false), Ok(Commit::Configure));
}

#[test]
fn a_surface_without_a_role_is_never_mapped() {
    let mut surfaces = Surfaces::default();
    let mut shell = Shell::default();
    let id = shell.create(surfaces.create(), 1, 2, 3).unwrap();
    assert_eq!(commit(&mut shell, id, false), Ok(Commit::Nothing));
    assert_eq!(commit(&mut shell, id, true), Err(Unconfigured));
}

#[test]
fn accepts_the_most_surfaces_and_rejects_more() {
    let mut surfaces = Surfaces::default();
    let surface = surfaces.create();
    let mut shell = Shell::default();
    let ids: Vec<_> = (0..MAX_SURFACES)
        .map(|_| shell.create(surface, 1, 2, 3).unwrap())
        .collect();
    assert!(shell.create(surface, 1, 2, 3).is_none());
    shell.remove(ids[0]);
    assert!(shell.create(surface, 1, 2, 3).is_some());
}

#[test]
fn contradicting_limits_are_noticed() {
    let mut limits = Limits {
        min: (100, 0),
        max: (200, 50),
    };
    assert!(!limits.clash());
    limits.min.0 = 201;
    assert!(limits.clash());
}

/// Whether it has a geometry, and its least size.
fn stands(shell: &Shell, id: XdgId) -> (bool, (i32, i32)) {
    let x = shell.get(id).unwrap();
    let Kind::Toplevel(t) = &x.kind else {
        panic!("no toplevel");
    };
    (x.geometry.is_some(), t.limits.min)
}

#[test]
fn what_is_asked_of_a_window_counts_from_its_commit() {
    let (mut shell, id) = toplevel();
    let asked = &mut shell.get_mut(id).unwrap().asked;
    asked.geometry = Some(Rect::new(1, 2, 30, 40));
    asked.limits.min = (3, 4);
    assert_eq!(stands(&shell, id), (false, (0, 0)));
    // Also with the initial one, whose answer may depend on it.
    assert_eq!(commit(&mut shell, id, false), Ok(Commit::Configure));
    assert_eq!(stands(&shell, id), (true, (3, 4)));
    // It stays without being asked again.
    commit(&mut shell, id, false).unwrap();
    assert_eq!(stands(&shell, id), (true, (3, 4)));
}

#[test]
fn only_a_mapped_windows_other_limits_are_news() {
    let (mut shell, id) = toplevel();
    let ask = |shell: &mut Shell, min| shell.get_mut(id).unwrap().asked.limits.min = min;
    ask(&mut shell, (3, 4));
    commit(&mut shell, id, false).unwrap();
    acknowledge(&mut shell, id);
    ask(&mut shell, (5, 6));
    assert_eq!(commit(&mut shell, id, true), Ok(Commit::Map));
    ask(&mut shell, (5, 6));
    assert_eq!(commit(&mut shell, id, true), Ok(Commit::Nothing));
    ask(&mut shell, (7, 8));
    assert_eq!(commit(&mut shell, id, true), Ok(Commit::Limited));
    assert_eq!(commit(&mut shell, id, true), Ok(Commit::Nothing));
}
