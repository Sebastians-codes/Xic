use super::*;
use crate::backend::drm::XRGB8888;

/// A progressive mode refreshing `hertz` times a second.
fn timed(width: u16, height: u16, hertz: u32, preferred: bool) -> ModeInfo {
    let (htotal, vtotal) = (width + 160, height + 40);
    ModeInfo {
        clock: u32::from(htotal) * u32::from(vtotal) * hertz / 1000,
        hdisplay: width,
        vdisplay: height,
        htotal,
        vtotal,
        kind: if preferred {
            uapi::MODE_TYPE_PREFERRED
        } else {
            0
        },
        ..ModeInfo::default()
    }
}

fn connector_of(id: u32, kind: u32, connected: bool) -> Connector {
    Connector {
        id,
        kind: (kind, id),
        connected,
        modes: vec![timed(800, 600, 60, true)],
        ..Connector::default()
    }
}

#[test]
fn accepts_the_preferred_size_at_its_highest_rate() {
    let modes = [
        timed(2560, 1600, 60, true),
        timed(3840, 2160, 30, false),
        timed(2560, 1600, 165, false),
        timed(1920, 1200, 240, false),
    ];
    let chosen = mode(&modes).unwrap();
    assert_eq!((chosen.hdisplay, chosen.vdisplay), (2560, 1600));
    assert_eq!(millihertz(&chosen), 165_000);
    assert_eq!(refresh_ns(&chosen), 6_060_606);
}

#[test]
fn accepts_the_largest_size_where_none_is_preferred() {
    let modes = [timed(800, 600, 75, false), timed(1920, 1080, 60, false)];
    assert_eq!(mode(&modes).unwrap().hdisplay, 1920);
}

#[test]
fn rejects_interlaced_modes_and_an_empty_list() {
    let mut interlaced = timed(1920, 1080, 60, true);
    interlaced.flags = uapi::MODE_FLAG_INTERLACE;
    assert_eq!(mode(&[interlaced]), None);
    assert_eq!(mode(&[]), None);
    assert_eq!(refresh_ns(&ModeInfo::default()), 0);
}

#[test]
fn accepts_the_built_in_panel_before_other_displays_and_a_named_one() {
    let all = [connector_of(1, 11, true), connector_of(2, 14, true)];
    assert_eq!(connector(&all, None).unwrap().name(), "eDP-2");
    assert_eq!(connector(&all, Some("HDMI-A-1")).unwrap().id, 1);
    assert_eq!(connector(&all[..1], None).unwrap().id, 1);
}

#[test]
fn rejects_connectors_without_a_display_or_a_mode_and_unknown_names() {
    let mut empty = connector_of(1, 14, true);
    empty.modes.clear();
    let all = [empty, connector_of(2, 14, false)];
    assert!(connector(&all, None).is_none());
    assert!(connector(&[connector_of(1, 14, true)], Some("DP-1")).is_none());
}

#[test]
fn accepts_the_crtc_in_use_and_else_the_first_that_can() {
    let mut c = connector_of(1, 14, true);
    (c.crtcs, c.crtc) = (0b110, 30);
    assert_eq!(crtc(&c, &[10, 20, 30]), Some(2));
    c.crtc = 10;
    assert_eq!(crtc(&c, &[10, 20, 30]), Some(1));
    c.crtcs = 0b1000;
    assert_eq!(crtc(&c, &[10, 20, 30]), None);
}

#[test]
fn accepts_only_a_primary_plane_of_that_crtc_with_the_format() {
    let plane_of = |id, crtcs, primary, formats: &[u32]| Plane {
        id,
        crtcs,
        primary,
        formats: formats.to_vec(),
    };
    let planes = [
        plane_of(1, 0b10, false, &[XRGB8888]),
        plane_of(2, 0b01, true, &[XRGB8888]),
        plane_of(3, 0b10, true, &[7]),
        plane_of(4, 0b10, true, &[7, XRGB8888]),
    ];
    assert_eq!(plane(&planes, 1, XRGB8888).map(|p| p.id), Some(4));
    assert!(plane(&planes[..3], 1, XRGB8888).is_none());
}

/// An `IN_FORMATS` blob of these formats and (mask, offset, modifier).
fn blob(formats: &[u32], entries: &[(u64, u32, u64)]) -> Vec<u8> {
    let first = 24 + formats.len() * 4;
    let header = [
        1,
        0,
        formats.len() as u32,
        24,
        entries.len() as u32,
        first as u32,
    ];
    let mut out: Vec<u8> = header.iter().flat_map(|w| w.to_ne_bytes()).collect();
    out.extend(formats.iter().flat_map(|f| f.to_ne_bytes()));
    for &(mask, offset, modifier) in entries {
        out.extend(mask.to_ne_bytes());
        out.extend(offset.to_ne_bytes());
        out.extend([0; 4]);
        out.extend(modifier.to_ne_bytes());
    }
    out
}

#[test]
fn accepts_the_modifiers_whose_mask_names_the_format() {
    let blob = blob(&[7, XRGB8888], &[(0b10, 0, 5), (0b01, 0, 6), (1, 1, 8)]);
    assert_eq!(modifiers(&blob, XRGB8888), [5, 8]);
    assert_eq!(modifiers(&blob, 7), [6]);
}

#[test]
fn rejects_a_format_not_listed_and_a_blob_cut_short() {
    let whole = blob(&[7], &[(1, 0, 5)]);
    assert!(modifiers(&whole, XRGB8888).is_empty());
    assert!(modifiers(&whole[..whole.len() - 1], 7).is_empty());
    assert!(modifiers(&[], 7).is_empty());
}
