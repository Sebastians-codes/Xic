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

#[test]
fn maps_after_the_initial_commit_and_the_ack() {
    let (mut shell, id) = toplevel();
    assert_eq!(shell.commit(id, false), Ok(Commit::Configure));
    assert_eq!(shell.commit(id, false), Ok(Commit::Nothing));
    acknowledge(&mut shell, id);
    assert_eq!(shell.commit(id, true), Ok(Commit::Map));
    assert_eq!(shell.commit(id, true), Ok(Commit::Nothing));
}

#[test]
fn refuses_content_before_the_ack() {
    let (mut shell, id) = toplevel();
    assert_eq!(shell.commit(id, true), Err(Unconfigured));
    shell.commit(id, false).unwrap();
    assert_eq!(shell.commit(id, true), Err(Unconfigured));
}

#[test]
fn unmapping_starts_over() {
    let (mut shell, id) = toplevel();
    shell.commit(id, false).unwrap();
    acknowledge(&mut shell, id);
    shell.commit(id, true).unwrap();
    assert_eq!(shell.commit(id, false), Ok(Commit::Unmap));
    assert_eq!(shell.commit(id, true), Err(Unconfigured));
    assert_eq!(shell.commit(id, false), Ok(Commit::Configure));
}

#[test]
fn a_surface_without_a_role_is_never_mapped() {
    let mut surfaces = Surfaces::default();
    let mut shell = Shell::default();
    let id = shell.create(surfaces.create(), 1, 2, 3).unwrap();
    assert_eq!(shell.commit(id, false), Ok(Commit::Nothing));
    assert_eq!(shell.commit(id, true), Err(Unconfigured));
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
    let mut toplevel = Toplevel {
        min: (100, 0),
        max: (200, 50),
        ..Toplevel::default()
    };
    assert!(!toplevel.limits_clash());
    toplevel.min.0 = 201;
    assert!(toplevel.limits_clash());
}
