use super::*;

fn near(a: f32, b: f32, by: f32) -> bool {
    (a - b).abs() <= by
}

/// What a curve does at `hz`.
fn at(bands: &Bands, hz: f32) -> f32 {
    let all = curve(bands, 2001);
    all[(place(hz) * 2000.0).round() as usize]
}

fn with(i: usize, band: Band) -> Bands {
    let mut all = FLAT;
    all[i] = band;
    all
}

#[test]
fn a_band_does_what_it_says_where_it_is() {
    for db in [-9.0, 6.0] {
        let peak = with(3, Band { hz: 1000.0, db, q: 2.0 });
        assert!(near(at(&peak, 1000.0), db, 0.02));
        assert!(near(at(&peak, 40.0), 0.0, 0.1) && near(at(&peak, 15_000.0), 0.0, 0.1));
        let low = with(0, Band { hz: 200.0, db, q: 0.7 });
        assert!(near(at(&low, 20.0), db, 0.1) && near(at(&low, 5000.0), 0.0, 0.1));
        assert!(near(at(&low, 200.0), db / 2.0, 0.1), "half of it where it is");
        let high = with(BANDS - 1, Band { hz: 5000.0, db, q: 0.7 });
        assert!(near(at(&high, 20_000.0), db, 0.2) && near(at(&high, 200.0), 0.0, 0.1));
        assert!(near(at(&high, 5000.0), db / 2.0, 0.1));
    }
}

#[test]
fn a_narrow_band_leaves_more_beside_it_alone() {
    let beside = |q| at(&with(3, Band { hz: 1000.0, db: 10.0, q }), 1500.0);
    assert!(beside(0.5) > beside(1.0) && beside(1.0) > beside(4.0));
}

#[test]
fn flat_changes_nothing_and_bands_add_up() {
    assert!(curve(&FLAT, 64).iter().all(|&db| db == 0.0));
    let mut both = FLAT;
    both[2].db = 4.0;
    both[5].db = -6.0;
    let one: Vec<f32> = band_curve(2, both[2], 50);
    let two: Vec<f32> = band_curve(5, both[5], 50);
    assert!(curve(&both, 50).iter().zip(one.iter().zip(&two)).all(|(&all, (a, b))| near(all, a + b, 1e-3)));
}

#[test]
fn it_is_as_much_quieter_as_the_curve_goes_up() {
    assert_eq!(quieter(&FLAT), 0.0);
    assert_eq!(quieter(&with(2, Band { hz: 300.0, db: -8.0, q: 1.0 })), 0.0);
    assert!(near(quieter(&with(2, Band { hz: 300.0, db: 8.0, q: 1.0 })), 8.0, 0.05));
    for (_, name, bands) in BUILT_IN {
        assert!((0.0..=9.0).contains(&quieter(&bands)), "{name} is quiet");
    }
}

#[test]
fn a_place_on_the_graph_is_a_tone_and_back() {
    assert_eq!((place(20.0), place(20_000.0)), (0.0, 1.0));
    assert_eq!((place(1.0), hz_at(2.0).round()), (0.0, 20_000.0));
    for hz in [31.0, 440.0, 9999.0] {
        assert!(near(hz_at(place(hz)), hz, hz * 1e-3));
    }
}

#[test]
fn an_output_plays_what_was_picked_for_it() {
    let mut eq = Equalizer::default();
    assert_eq!((eq.of("a").0, eq.of("a").1.name.as_str()), (false, "Bass"));
    eq.pick("a", 5);
    eq.turn("b", true);
    assert_eq!((eq.of("a").0, eq.of("a").1.name.as_str()), (true, "Voice"));
    assert_eq!((eq.of("b").0, eq.of("b").1.id), (true, 1));
    eq.turn("a", false);
    assert_eq!((eq.of("a").0, eq.of("a").1.id), (false, 5), "which it was stays");
    assert_eq!(eq.kept.wishes().keys().collect::<Vec<_>>(), ["b"]);
}

#[test]
fn rejects_a_curve_that_is_not_there_and_an_output_without_a_name() {
    let mut eq = Equalizer::default();
    eq.pick("a", 99);
    eq.pick("", 1);
    assert_eq!(eq.kept, Kept::default());
}

#[test]
fn the_users_curves_are_named_changed_and_taken_away() {
    let mut eq = Equalizer::default();
    let voice = eq.curve(5).unwrap();
    let (a, b) = (eq.add(None).unwrap(), eq.add(Some(&voice)).unwrap());
    let c = eq.add(Some(&voice)).unwrap();
    let names: Vec<_> = eq.curves().map(|c| c.name).take(3).collect();
    assert_eq!(names, ["Voice 3", "Voice 2", "My curve"], "the newest is first");
    assert!(eq.curve(b).unwrap().own() && !voice.own());
    assert_eq!(eq.curve(b).unwrap().bands, voice.bands);
    eq.change(a, |bands| (bands[0].db, bands[1].hz, bands[2].q) = (99.0, 1.0, f32::NAN));
    let bands = eq.curve(a).unwrap().bands;
    assert_eq!((bands[0].db, bands[1].hz, bands[2].q), (DB, HZ.0, 1.0));
    eq.rename(a, "  Mine, and it is far too long  ");
    assert_eq!(eq.curve(a).unwrap().name, "Mine, and it is fa");
    eq.rename(a, " ");
    assert_eq!(eq.curve(a).unwrap().name, "Mine, and it is fa");
    eq.pick("out", c);
    eq.delete(c);
    assert_eq!((eq.curve(c), eq.of("out").0), (None, false), "nothing is played of what is gone");
    // Those that come with xiq are nobody's to change.
    eq.change(5, |bands| bands[0].db = 1.0);
    eq.delete(5);
    assert_eq!(eq.curve(5), Some(voice));
}

#[test]
fn there_are_only_so_many_curves() {
    let mut eq = Equalizer::default();
    assert!((0..MOST).all(|_| eq.add(None).is_some()));
    assert_eq!(eq.add(None), None);
    let mut names: Vec<_> = eq.curves().map(|c| c.name).collect();
    assert!(names.iter().all(|n| n.chars().count() <= LETTERS));
    names.sort();
    names.dedup();
    assert_eq!(names.len(), MOST + BUILT_IN.len(), "each has a name of its own");
}
