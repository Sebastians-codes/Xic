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
fn music_is_as_loud_with_a_curve_as_without() {
    assert_eq!(quieter(&FLAT), 0.0);
    assert_eq!(quieter(&with(2, Band { hz: 300.0, db: -8.0, q: 1.0 })), 0.0, "that is not made up for");
    // All of it up is no louder; a part is made up for by as much as is heard of it.
    let mut all = FLAT;
    (all[0], all[7]) = (Band { hz: 1000.0, db: 6.0, q: 0.5 }, Band { hz: 1000.0, db: 6.0, q: 0.5 });
    assert!(near(quieter(&all), 6.0, 0.3), "{}", quieter(&all));
    let up = |hz| quieter(&with(2, Band { hz, db: 8.0, q: 1.0 }));
    assert!((2.0..5.0).contains(&up(300.0)) && up(30.0) < 1.5 && up(16_000.0) < 0.5, "{} {} {}", up(300.0), up(30.0), up(16_000.0));
    for (_, name, bands) in BUILT_IN {
        let highest = curve(&bands, 128).into_iter().fold(0.0, f32::max);
        assert!(quieter(&bands) <= highest.min(5.0), "{name} is {} quieter", quieter(&bands));
    }
}

/// How far up or down a curve that comes with xiq brings those tones.
fn brings(name: &str, tones: &[f32]) -> Vec<f32> {
    let bands = BUILT_IN.iter().find(|c| c.1 == name).unwrap().2;
    let filters: Vec<Filter> = bands.iter().enumerate().map(|(i, b)| Filter::of(i, *b)).collect();
    tones.iter().map(|&hz| filters.iter().map(|f| f.db(f64::from(hz))).sum::<f64>() as f32).collect()
}

#[test]
fn the_curves_of_xiq_go_through_the_numbers_they_are_from() {
    let sliders = [32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16_000.0];
    let itunes = [
        ("Bass boost", [5.5, 4.25, 3.5, 2.5, 1.25, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ("Less bass", [-5.5, -4.25, -3.5, -2.5, -1.25, 0.0, 0.0, 0.0, 0.0, 0.0]),
        ("Treble boost", [0.0, 0.0, 0.0, 0.0, 0.0, 1.25, 2.5, 3.5, 4.25, 5.5]),
        ("Less treble", [0.0, 0.0, 0.0, 0.0, 0.0, -1.25, -2.5, -3.5, -4.25, -5.5]),
        ("Vocals", [-1.5, -3.0, -3.0, 1.5, 3.75, 3.75, 3.0, 1.5, 0.0, -1.5]),
        ("Speech", [-3.46, -0.47, 0.0, 0.69, 3.46, 4.61, 4.84, 4.28, 2.54, 0.0]),
        ("Rock", [5.0, 4.0, 3.0, 1.5, -0.5, -1.0, 0.5, 2.5, 3.5, 4.5]),
        ("Pop", [-1.5, -1.0, 0.0, 2.0, 4.0, 4.0, 2.0, 0.0, -1.0, -1.5]),
        ("Hip-Hop", [5.0, 4.25, 1.5, 3.0, -1.0, -1.0, 1.5, -0.5, 2.0, 3.0]),
        ("Electronic", [4.25, 3.8, 1.2, 0.0, -2.15, 2.25, 0.85, 1.25, 3.95, 4.8]),
        ("Dance", [3.57, 6.55, 4.99, 0.0, 1.92, 3.65, 5.15, 4.54, 3.59, 0.0]),
        ("R&B", [2.62, 6.92, 5.65, 1.33, -2.19, -1.5, 2.32, 2.65, 3.0, 3.75]),
        ("Jazz", [4.0, 3.0, 1.5, 2.25, -1.5, -1.5, 0.0, 1.5, 3.0, 3.75]),
        ("Classical", [4.75, 3.75, 3.0, 2.5, -1.5, -1.5, 0.0, 2.25, 3.25, 3.75]),
    ];
    for (name, wanted) in itunes {
        let is = brings(name, &sliders);
        assert!(is.iter().zip(wanted).all(|(a, b)| near(*a, b, 0.01)), "{name}: {is:?}");
    }
    let harman = brings("Harman", &[20.0, 600.0, 18_000.0]);
    assert!(near(harman[0], 6.4, 0.1) && harman[1].abs() < 0.2 && near(harman[2], -1.4, 0.1), "{harman:?}");
    // By the contours of ISO 226: what is 60 phon there and what is 80.
    let quiet = brings("Low volume", &[31.5, 63.0, 125.0, 250.0, 1000.0, 4000.0, 10_000.0]);
    assert!(quiet.iter().zip([9.432, 7.582, 5.474, 3.227, -0.0, -0.742, 1.419]).all(|(a, b)| near(*a, b, 0.015)), "{quiet:?}");
}

#[test]
fn no_number_is_used_twice_nor_one_of_those_that_are_gone() {
    let mut ids: Vec<u32> = BUILT_IN.iter().map(|c| c.0).collect();
    assert!(ids.iter().all(|id| (11..OWN).contains(id)));
    ids.dedup();
    assert_eq!(ids.len(), BUILT_IN.len());
    // What an output had of them is no longer played, rather than another.
    let mut eq = Equalizer::default();
    eq.kept.outputs.insert("a".into(), Choice { on: true, curve: 5 });
    assert_eq!((eq.of("a").0, eq.of("a").1.id), (false, 11));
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
    assert_eq!((eq.of("a").0, eq.of("a").1.name.as_str()), (false, "Harman"));
    eq.pick("a", 17);
    eq.turn("b", true);
    assert_eq!((eq.of("a").0, eq.of("a").1.name.as_str()), (true, "Vocals"));
    assert_eq!((eq.of("b").0, eq.of("b").1.id), (true, 11));
    eq.turn("a", false);
    assert_eq!((eq.of("a").0, eq.of("a").1.id), (false, 17), "which it was stays");
    assert_eq!(eq.kept.wishes().keys().collect::<Vec<_>>(), ["b"]);
}

#[test]
fn rejects_a_curve_that_is_not_there_and_an_output_without_a_name() {
    let mut eq = Equalizer::default();
    eq.pick("a", 99);
    eq.pick("", 11);
    assert_eq!(eq.kept, Kept::default());
}

#[test]
fn the_users_curves_are_named_changed_and_taken_away() {
    let mut eq = Equalizer::default();
    let voice = eq.curve(17).unwrap();
    let (a, b) = (eq.add(None).unwrap(), eq.add(Some(&voice)).unwrap());
    let c = eq.add(Some(&voice)).unwrap();
    let names: Vec<_> = eq.curves().map(|c| c.name).take(3).collect();
    assert_eq!(names, ["Vocals 3", "Vocals 2", "My curve"], "the newest is first");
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
    assert_eq!(eq.curve(17), Some(voice));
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
