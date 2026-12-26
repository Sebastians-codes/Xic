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
fn accepts_every_display_the_built_in_panel_first_or_only_the_one_named() {
    let all = [connector_of(1, 11, true), connector_of(2, 14, true)];
    let ids = |found: Vec<&Connector>| found.iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(ids(shown(&all, None)), [2, 1]);
    assert_eq!(ids(shown(&all, Some("HDMI-A-1"))), [1]);
    assert_eq!(all[1].name(), "eDP-2");
}

#[test]
fn rejects_connectors_without_a_display_or_a_mode_and_unknown_names() {
    let mut empty = connector_of(1, 14, true);
    empty.modes.clear();
    let all = [empty, connector_of(2, 14, false)];
    assert!(shown(&all, None).is_empty());
    assert!(shown(&[connector_of(1, 14, true)], Some("DP-1")).is_empty());
}

#[test]
fn accepts_the_panels_highest_rate_but_another_displays_preference() {
    let modes = vec![timed(1920, 1080, 60, true), timed(1920, 1080, 144, false)];
    let mut c = connector_of(1, 14, true);
    c.modes = modes;
    assert_eq!(millihertz(&mode_for(&c).unwrap()), 144_000);
    c.kind.0 = 11;
    assert_eq!(millihertz(&mode_for(&c).unwrap()), 60_000);
    c.modes[0].kind = 0;
    assert_eq!(millihertz(&mode_for(&c).unwrap()), 144_000);
}

fn wish(w: i32, h: i32, hertz: Option<u32>) -> Wish {
    Wish {
        name: "HDMI-A-1".into(),
        size: Size { w, h },
        refresh: hertz.map(|hz| hz * 1000),
    }
}

/// A display that prefers 60 Hz, and offers one size twice and one interlaced.
fn beside() -> Connector {
    let mut interlaced = timed(1920, 1080, 50, false);
    interlaced.flags = uapi::MODE_FLAG_INTERLACE;
    let mut again = timed(1920, 1080, 60, false);
    again.flags = 1;
    let mut c = connector_of(1, 11, true);
    c.modes = vec![
        timed(1920, 1080, 60, true),
        interlaced,
        again,
        timed(1280, 720, 60, false),
        timed(1920, 1080, 144, false),
    ];
    c
}

#[test]
fn accepts_a_mode_the_display_offers_and_says_which_there_are() {
    let c = beside();
    let found = offer(&c, Some(&wish(1920, 1080, Some(144))), &[]).unwrap();
    assert_eq!((found.mode, found.usual), (c.modes[4], c.modes[0]));
    let all: Vec<_> = found
        .all
        .iter()
        .map(|m| (m.size.w, m.refresh / 1000))
        .collect();
    assert_eq!(all, [(1920, 144), (1920, 60), (1280, 60)]);
    let marks: Vec<_> = found.all.iter().map(|m| (m.current, m.usual)).collect();
    assert_eq!(marks, [(true, false), (false, true), (false, false)]);
}

#[test]
fn rejects_a_mode_that_is_not_offered_or_was_refused_for_the_usual_one() {
    let c = beside();
    let set = |wish: Wish, refused: &[ModeInfo]| offer(&c, Some(&wish), refused).unwrap().mode;
    assert_eq!(set(wish(2560, 1440, None), &[]), c.modes[0]);
    assert_eq!(
        set(wish(1920, 1080, Some(50)), &[]),
        c.modes[0],
        "interlaced"
    );
    assert_eq!(set(wish(1920, 1080, None), &c.modes[4..]), c.modes[0]);
    assert_eq!(offer(&c, None, &[]).unwrap().mode, c.modes[0]);
    assert_eq!(offer(&Connector::default(), None, &[]), None);
}

fn plane_of(id: u32, crtcs: u32, primary: bool, formats: &[u32]) -> Plane {
    Plane {
        id,
        crtcs,
        primary,
        cursor: false,
        formats: formats.to_vec(),
    }
}

/// Three CRTCs, each with a primary plane, and an overlay anyone may use.
fn planes() -> [Plane; 4] {
    [
        plane_of(40, 0b111, false, &[XRGB8888]),
        plane_of(41, 0b001, true, &[XRGB8888]),
        plane_of(42, 0b010, true, &[7, XRGB8888]),
        plane_of(43, 0b100, true, &[XRGB8888]),
    ]
}

fn fed(id: u32, crtcs: u32, crtc: u32) -> Connector {
    let mut c = connector_of(id, 11, true);
    (c.crtcs, c.crtc) = (crtcs, crtc);
    c
}

fn feed(connector: u32, crtc: usize, plane: u32) -> Feed {
    Feed {
        connector,
        crtc,
        plane,
    }
}

#[test]
fn accepts_each_display_on_a_crtc_of_its_own_the_one_in_use_first() {
    // The first is fed by the second CRTC now; the second would like it too.
    let (a, b) = (fed(1, 0b111, 20), fed(2, 0b110, 20));
    let found = assign(&[&a, &b], &[10, 20, 30], &planes(), &[], XRGB8888);
    assert_eq!(found, [feed(1, 1, 42), feed(2, 2, 43)]);
}

#[test]
fn accepts_what_was_kept_as_it_was_when_another_is_plugged_in() {
    let (a, b) = (fed(1, 0b111, 0), fed(2, 0b111, 0));
    let kept = [feed(2, 0, 41)];
    let found = assign(&[&a, &b], &[10, 20, 30], &planes(), &kept, XRGB8888);
    assert_eq!(found, [feed(2, 0, 41), feed(1, 1, 42)]);
    // And what was unplugged gives its CRTC up.
    let found = assign(&[&a], &[10, 20, 30], &planes(), &found, XRGB8888);
    assert_eq!(found, [feed(1, 1, 42)]);
}

#[test]
fn rejects_a_display_no_crtc_or_plane_is_left_for() {
    let (a, b) = (fed(1, 0b001, 0), fed(2, 0b001, 0));
    let found = assign(&[&a, &b], &[10, 20, 30], &planes(), &[], XRGB8888);
    assert_eq!(found, [feed(1, 0, 41)]);
    assert!(assign(&[&a], &[10], &planes()[..1], &[], XRGB8888).is_empty());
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

#[test]
fn accepts_a_cursor_plane_of_the_crtc_and_rejects_all_others() {
    let cursor = |id, crtcs| Plane {
        cursor: true,
        ..plane_of(id, crtcs, false, &[XRGB8888])
    };
    let planes = [
        plane_of(1, 3, true, &[XRGB8888]),
        cursor(2, 1),
        cursor(3, 2),
        cursor(4, 3),
    ];
    assert_eq!(cursor_plane(&planes, 0, XRGB8888, &[]), Some(2));
    assert_eq!(cursor_plane(&planes, 1, XRGB8888, &[]), Some(3));
    assert_eq!(cursor_plane(&planes, 1, XRGB8888, &[3]), Some(4));
    assert_eq!(cursor_plane(&planes, 1, XRGB8888, &[3, 4]), None);
    assert_eq!(
        cursor_plane(&planes, 0, XRGB8888 + 1, &[]),
        None,
        "its format"
    );
}

#[test]
fn accepts_an_overlay_plane_of_the_crtc_and_rejects_primary_cursor_and_taken_ones() {
    let cursor = Plane {
        cursor: true,
        ..plane_of(2, 3, false, &[XRGB8888])
    };
    let planes = [
        plane_of(1, 3, true, &[XRGB8888]),
        cursor,
        plane_of(3, 1, false, &[XRGB8888]),
        plane_of(4, 2, false, &[XRGB8888]),
    ];
    assert_eq!(overlay_plane(&planes, 0, XRGB8888, &[]), Some(3));
    assert_eq!(overlay_plane(&planes, 1, XRGB8888, &[]), Some(4));
    assert_eq!(overlay_plane(&planes, 0, XRGB8888, &[3]), None);
    assert_eq!(overlay_plane(&planes, 0, XRGB8888 + 1, &[]), None);
}
