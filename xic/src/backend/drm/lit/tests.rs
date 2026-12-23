use super::*;
use crate::backend::drm::atomic::{PlaneProps, Request};

const CRTC_ID: u32 = 10;
const ACTIVE: u32 = 20;
const MODE_ID: u32 = 21;
const FB_ID: u32 = 30;
const PLANE_CRTC: u32 = 31;

/// Display `at`'s connector, CRTC and plane.
fn ids(at: u32) -> (u32, u32, u32) {
    (100 + at, 200 + at, 300 + at)
}

/// The way from connector `connector` over CRTC and plane `fed`.
fn way(connector: u32, fed: u32) -> Pipe {
    Pipe {
        vrr: None,
        colours: None,
        pointer: None,
        above: None,
        connector: ids(connector).0,
        crtc: ids(fed).1,
        plane: ids(fed).2,
        connector_crtc: CRTC_ID,
        active: ACTIVE,
        mode: MODE_ID,
        plane_props: PlaneProps {
            framebuffer: FB_ID,
            crtc: PLANE_CRTC,
            source: [32, 33, 34, 35],
            place: [36, 37, 38, 39],
        },
        in_fence: None,
    }
}

/// A card with two connectors, CRTCs and planes, all dark.
fn dark() -> Lit {
    let mut card = Lit::default();
    for at in 0..2 {
        let (connector, crtc, plane) = ids(at);
        card.connectors.push(Connector {
            id: connector,
            property: CRTC_ID,
            crtc: 0,
        });
        card.crtcs.push(Crtc {
            id: crtc,
            active: (ACTIVE, 0),
            mode: (MODE_ID, 0),
        });
        card.planes.push(Plane {
            id: plane,
            framebuffer: (FB_ID, 0),
            crtc: (PLANE_CRTC, 0),
        });
    }
    card
}

/// What the console left: connector `connector` lit over CRTC `fed`.
fn left(connector: u32, fed: u32) -> Lit {
    let request = way(connector, fed).modeset(9, (10, 10), 5, None, &[]);
    applied(dark(), &request).expect("a state that stands")
}

/// The card after `request`, refused as the kernel refuses it: every CRTC
/// with a mode has just one connector and every connector's CRTC a mode, and
/// so for a lit plane.
fn applied(mut card: Lit, request: &Request) -> Result<Lit, String> {
    let arrays = request.arrays();
    let mut values = arrays.properties.iter().zip(&arrays.values);
    for (&object, &count) in arrays.objects.iter().zip(&arrays.counts) {
        for (&property, &value) in values.by_ref().take(count as usize) {
            for c in card.connectors.iter_mut().filter(|c| c.id == object) {
                if property == CRTC_ID {
                    c.crtc = value;
                }
            }
            for c in card.crtcs.iter_mut().filter(|c| c.id == object) {
                match property {
                    ACTIVE => c.active.1 = value,
                    _ => c.mode.1 = value,
                }
            }
            for p in card.planes.iter_mut().filter(|p| p.id == object) {
                match property {
                    FB_ID => p.framebuffer.1 = value,
                    PLANE_CRTC => p.crtc.1 = value,
                    _ => {}
                }
            }
        }
    }
    for crtc in &card.crtcs {
        let fed = card.connectors.iter();
        let fed = fed.filter(|c| c.crtc == u64::from(crtc.id)).count();
        if fed != usize::from(crtc.mode.1 != 0) {
            return Err(format!("CRTC {}: {fed} connectors", crtc.id));
        }
    }
    for plane in card.planes.iter().filter(|p| p.framebuffer.1 != 0) {
        let on = |c: &&Crtc| u64::from(c.id) == plane.crtc.1 && c.mode.1 != 0;
        if card.crtcs.iter().find(on).is_none() {
            return Err(format!("plane {} lit on no CRTC", plane.id));
        }
    }
    Ok(card)
}

fn set(card: &Lit, pipe: Pipe, kept: &[Pipe]) -> Result<Lit, String> {
    let others = others(card, &[kept, &[pipe]].concat());
    applied(card.clone(), &pipe.modeset(7, (10, 10), 6, None, &others))
}

#[test]
fn accepts_two_displays_set_one_by_one_over_what_the_console_left() {
    // At boot the second display is lit on the CRTC the first is to get, and
    // the first is dark.
    let (first, second) = (way(0, 0), way(1, 1));
    let boot = left(1, 0);
    let displays = [(0, true, first), (1, true, second)];
    let kept = standing(displays.into_iter(), 0);
    assert_eq!(kept, []);
    let card = set(&boot, first, &kept).expect("the first display's mode set");
    let displays = [(0, false, first), (1, true, second)];
    let kept = standing(displays.into_iter(), 1);
    assert_eq!(kept, [first]);
    let card = set(&card, second, &kept).expect("and the second's");
    assert_eq!(card.connectors[0].crtc, u64::from(first.crtc));
    assert_eq!(card.connectors[1].crtc, u64::from(second.crtc));
}

#[test]
fn rejects_a_mode_set_that_leaves_a_display_of_ours_not_yet_set_as_it_was() {
    // What kept every display of ours: two connectors on one CRTC.
    let refused = set(&left(1, 0), way(0, 0), &[way(1, 1)]);
    assert_eq!(refused, Err("CRTC 200: 2 connectors".to_owned()));
}

#[test]
fn a_crtc_with_a_mode_but_switched_off_is_darkened_too() {
    let mut card = left(1, 0);
    card.crtcs[0].active.1 = 0;
    set(&card, way(0, 1), &[]).expect("nothing is left without its connector");
}

#[test]
fn only_what_is_lit_and_not_kept_is_darkened() {
    assert_eq!(others(&dark(), &[]), []);
    assert_eq!(others(&left(0, 0), &[way(0, 0)]), []);
    assert_eq!(others(&left(0, 0), &[]).len(), 3);
}
