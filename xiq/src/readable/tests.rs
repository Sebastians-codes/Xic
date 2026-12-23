use super::*;

/// The blur's brightest backdrop as xic starts (its `blur-ceiling`).
const CEILING: f32 = 0.42;

/// (background, text): xiq's own theme, a black one, and a light one.
const THEMES: [(Rgba, Rgba); 3] = [
    ([0x1c, 0x1c, 0x24, 255], [0xcd, 0xcd, 0xcd, 255]),
    ([0, 0, 0, 179], [0xe1, 0xe1, 0xe1, 255]),
    ([0xf4, 0xf4, 0xf4, 255], [0x20, 0x20, 0x20, 255]),
];

/// Glass, Frosted, the blur's frost, a clear look's menus, a faint theme.
fn alphas(theme: u8) -> [u8; 5] {
    let of = |f: f32| (f32::from(theme) * f) as u8;
    [of(0.62), of(0.45), theme.min(217), of(0.75), of(0.1)]
}

#[test]
fn text_reads_over_the_worst_backdrop() {
    for (bg, fg) in THEMES {
        for alpha in alphas(bg[3]) {
            for brightest in [CEILING, 1.0] {
                let cover = cover(bg, alpha, fg, brightest);
                let share = dim_share(bg, cover, fg, brightest, 0.42);
                let main = contrast(bg, cover, fg, 1.0, brightest);
                let dim = contrast(bg, cover, fg, share, brightest);
                let of = (bg, alpha, brightest, cover, share);
                assert!(main >= MAIN, "main {main} {of:?}");
                assert!(dim >= SECONDARY, "secondary {dim} {of:?}");
                assert!(share <= DIM_MOST + 0.01, "secondary passes for main {of:?}");
            }
        }
    }
}

#[test]
fn a_small_label_has_room_for_the_pictures_rounding() {
    for (bg, fg) in &THEMES[..2] {
        for alpha in alphas(bg[3]) {
            let alpha = cover(*bg, alpha, *fg, 1.0);
            let part = |share: f32| [fg[0], fg[1], fg[2], (f32::from(fg[3]) * share).round() as u8];
            let side = part(0.08);
            let ink = lift(*bg, alpha, *fg, &[&[side]], part(0.42), 1.0, SMALL);
            let read = worst(*bg, alpha, &[&[side]], ink, 1.0);
            assert!(read >= SECONDARY + 0.1, "{read} {bg:?} {alpha}");
            // The chosen entry, on its own tint over the sidebar's.
            let chosen = [side, part(0.06)];
            let ink = lift(*bg, alpha, *fg, &[&chosen], *fg, 1.0, SMALL_MAIN);
            let read = worst(*bg, alpha, &[&chosen], ink, 1.0);
            assert!(read >= MAIN + 0.1, "{read} {bg:?} {alpha}");
        }
    }
}

#[test]
fn under_the_ceiling_a_dark_theme_keeps_its_background() {
    for (bg, fg) in &THEMES[..2] {
        // The Frosted look's.
        let alpha = (f32::from(bg[3]) * 0.45) as u8;
        assert_eq!(cover(*bg, alpha, *fg, CEILING), alpha, "{bg:?}");
        assert!(cover(*bg, alpha, *fg, 1.0) > alpha, "unblurred, white is behind: {bg:?}");
    }
}

#[test]
fn what_has_no_see_through_background_is_left() {
    let (bg, fg) = THEMES[0];
    for alpha in [0, 255] {
        assert_eq!(cover(bg, alpha, fg, 1.0), alpha);
        assert_eq!(dim_share(bg, alpha, fg, 1.0, 0.42), 0.42);
    }
    // Text as dark as its background reads on none: nothing to save.
    assert_eq!(cover(bg, 90, [0x30, 0x30, 0x30, 255], 1.0), 90);
}

#[test]
fn text_between_black_and_the_backdrop_reads_nowhere_near_it() {
    assert_eq!(contrast([128, 128, 128, 255], 0, [128, 128, 128, 255], 1.0, 1.0), 0.0);
}

#[test]
fn coloured_text_is_lifted_only_as_far_as_it_takes() {
    let (bg, fg) = THEMES[1];
    let red = [0xd8, 0x64, 0x7e, 255];
    let alpha = (f32::from(bg[3]) * 0.45) as u8;
    for least in [SECONDARY, MAIN] {
        let lifted = ink(bg, alpha, fg, red, CEILING, least);
        let got = worst(bg, alpha, &[&[], &[tint(fg)]], lifted, CEILING);
        assert!((least..least + 0.3).contains(&got), "{least}: {got} {lifted:?}");
        assert!(lifted[0] > lifted[1], "still red: {lifted:?}");
    }
    assert_eq!(ink(bg, 255, fg, red, CEILING, MAIN), red, "opaque: as it is");
    assert_eq!(ink(bg, alpha, fg, fg, CEILING, MAIN), fg, "reads already");
}

/// What text lies on in xiq besides the panel and one row's tint.
fn grounds(fg: Rgba) -> [(&'static str, Vec<Rgba>); 6] {
    let of = |a: f32| [fg[0], fg[1], fg[2], (255.0 * a) as u8];
    let track = crate::config::TRACK;
    [
        ("track", vec![track]),
        ("hovered track", vec![track, of(0.08)]),
        ("chosen row in the sidebar", vec![of(0.08), of(0.08)]),
        ("field", vec![of(0.10)]),
        ("pressed button", vec![of(0.16)]),
        ("urgent tile", vec![[0xd8, 0x64, 0x7e, 102]]),
    ]
}

#[test]
fn text_reads_on_the_fills_it_lies_on() {
    let (bg, fg) = THEMES[0];
    let dim = [fg[0], fg[1], fg[2], (255.0 * 0.62) as u8];
    for alpha in alphas(bg[3]) {
        for brightest in [CEILING, 1.0] {
            let alpha = cover(bg, alpha, fg, brightest);
            for (name, fills) in grounds(fg) {
                for (colour, least) in [(fg, MAIN), (dim, SECONDARY)] {
                    let lifted = lift(bg, alpha, fg, &[&fills], colour, brightest, least);
                    let got = worst(bg, alpha, &[&fills], lifted, brightest);
                    assert!(got >= least, "{name} {alpha} {brightest}: {got} < {least} {lifted:?}");
                }
            }
        }
    }
}
