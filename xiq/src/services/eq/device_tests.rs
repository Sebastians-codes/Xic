use super::*;

fn louder(db: f32) -> Bands {
    let mut all = FLAT;
    all[3].db = db;
    all
}

fn desk(wishes: &[(&str, Bands)]) -> Desk {
    let mut desk = Desk { wishes: wished(wishes), ..Default::default() };
    desk.outputs([(1, "speakers"), (2, "headset")].into_iter());
    desk
}

fn wished(all: &[(&str, Bands)]) -> Wishes {
    all.iter().map(|(name, bands)| (name.to_string(), *bands)).collect()
}

/// All that is set until nothing is left to do, and how long that takes.
fn until_done(desk: &mut Desk, from: Instant) -> (Vec<(u32, Set)>, Duration) {
    let (mut now, mut all) = (from, Vec::new());
    for _ in 0..100 {
        all.extend(desk.step(now));
        let Some(due) = desk.due() else { return (all, now - from) };
        assert!(due > now, "it would go round without waiting");
        now = due;
    }
    panic!("it never ends");
}

/// How loud the two chains are after each step.
fn levels(sets: &[(u32, Set)]) -> Vec<[f32; 2]> {
    let of = |(_, set): &(u32, Set)| match set {
        Set::Controls(all) if all[0].0 == "mix:Gain 1" => Some([all[0].1, all[1].1]),
        _ => None,
    };
    sets.iter().filter_map(of).collect()
}

#[test]
fn what_was_on_before_is_played_at_once() {
    let mut desk = desk(&[("speakers", louder(6.0))]);
    let (sets, took) = until_done(&mut desk, Instant::now());
    let [(1, Set::Graph(graph))] = &sets[..] else { panic!("{sets:?}") };
    assert!(graph.contains("name = a3 label = bq_peaking control = { Freq = 640.00 Q = 1.0000 Gain = 6.000 }"), "{graph}");
    assert!(graph.contains("name = b0 label = bq_lowshelf") && graph.contains("name = b7 label = bq_highshelf"));
    let level = format!("\"Gain 1\" = {:.5}", level(&louder(6.0)));
    assert!(graph.contains(&level) && !level.ends_with("1.00000") && graph.contains("\"Gain 2\" = 0.00000"), "music is as loud: {graph}");
    assert_eq!(took, Duration::ZERO);
}

#[test]
fn all_that_is_joined_in_the_graph_is_there_and_all_of_it_is_joined() {
    let graph = Chains::new(FLAT).graph();
    let words: Vec<&str> = graph.split_whitespace().collect();
    let after = |word: &str| -> Vec<String> {
        let all = words.windows(3).filter(|w| w[0] == word && w[1] == "=");
        all.map(|w| w[2].trim_matches('"').split(':').next().unwrap().to_owned()).collect()
    };
    let (nodes, from, to) = (after("name"), after("output"), after("input"));
    assert_eq!(nodes.len(), 2 + 2 * BANDS + 13);
    assert!(from.iter().chain(&to).all(|n| nodes.contains(n)));
    assert!(nodes.iter().all(|n| (n == "in" || to.contains(n)) && (n == "out" || from.contains(n))));
}

#[test]
fn what_is_turned_on_fades_in_from_how_it_was() {
    let mut desk = desk(&[]);
    assert_eq!(desk.step(Instant::now()), []);
    desk.wish(wished(&[("headset", louder(6.0))]));
    let (sets, took) = until_done(&mut desk, Instant::now());
    assert!(matches!(&sets[0], (2, Set::Graph(g)) if !g.contains("Gain = 6.000") && g.contains("\"Gain 1\" = 1.0")));
    let (2, Set::Controls(set)) = &sets[1] else { panic!("{sets:?}") };
    assert!(set.len() == 3 * BANDS && set.iter().all(|(name, _)| name.starts_with('b')), "only what is not heard is set");
    assert!(set.contains(&("b3:Gain".into(), 6.0)));
    let levels = levels(&sets);
    assert!((STEPS.0..=STEPS.1).contains(&(levels.len() as u32)));
    assert!(levels.windows(2).all(|w| w[1][0] < w[0][0] && w[1][1] > w[0][1]));
    let last = levels[levels.len() - 1];
    assert!(last[0] == 0.0 && (last[1] - level(&louder(6.0))).abs() < 1e-5, "{last:?}");
    assert!((Duration::from_millis(150)..Duration::from_millis(700)).contains(&took), "{took:?}");
}

#[test]
fn a_curve_that_keeps_changing_is_followed_from_chain_to_chain() {
    let mut desk = desk(&[("speakers", louder(1.0))]);
    let mut now = Instant::now();
    desk.step(now);
    let mut chains = Vec::new();
    for i in 0..60 {
        desk.wish(wished(&[("speakers", louder(1.0 + i as f32 * 0.1))]));
        now += Duration::from_millis(16);
        for (_, set) in desk.step(now) {
            let Set::Controls(all) = set else { panic!("all of it anew would click") };
            if let Some((name, db)) = all.iter().find(|(n, _)| n.ends_with("3:Gain")) {
                chains.push((name.chars().next().unwrap(), *db));
            }
        }
    }
    until_done(&mut desk, now);
    assert!(chains.len() > 3 && chains.windows(2).all(|w| w[0].0 != w[1].0 && w[0].1 < w[1].1), "{chains:?}");
    let c = desk.there[&1].1.as_ref().unwrap();
    assert_eq!(c.bands[c.live][3].db, 1.0 + 59.0 * 0.1, "the last one stays");
}

#[test]
fn what_is_turned_off_fades_out_and_leaves_nothing_behind() {
    let mut desk = desk(&[("speakers", louder(6.0)), ("headset", louder(3.0))]);
    let now = Instant::now();
    until_done(&mut desk, now);
    desk.wish(wished(&[("headset", louder(3.0))]));
    let (sets, _) = until_done(&mut desk, now);
    assert!(sets.iter().all(|(key, _)| *key == 1), "the other one plays on");
    assert_eq!(levels(&sets).last(), Some(&[0.0, 1.0]));
    assert_eq!(sets.last(), Some(&(1, Set::Graph(String::new()))));
    assert!(desk.busy());
    desk.wish(Wishes::new());
    until_done(&mut desk, now);
    assert!(!desk.busy());
}

#[test]
fn an_output_that_comes_back_plays_its_curve_again() {
    let mut desk = desk(&[("speakers", louder(6.0))]);
    let now = Instant::now();
    until_done(&mut desk, now);
    desk.outputs([(2, "headset")].into_iter());
    assert_eq!(until_done(&mut desk, now).0, []);
    desk.outputs([(2, "headset"), (3, "speakers")].into_iter());
    let (sets, _) = until_done(&mut desk, now);
    assert!(matches!(&sets[..], [(3, Set::Graph(_))]), "{sets:?}");
    desk.outputs([(2, "headset"), (3, "speakers")].into_iter());
    assert_eq!(until_done(&mut desk, now).0, [], "nor is one that stayed set again");
}

/// What is pulled at is to be heard soon; what is turned on has time.
#[test]
fn a_small_change_is_faded_to_sooner_than_a_large_one() {
    assert_eq!(steps(&louder(3.0), &louder(3.4)), STEPS.0);
    assert!(steps(&FLAT, &louder(3.0)) > STEPS.0);
    assert_eq!(steps(&louder(12.0), &louder(-12.0)), STEPS.1);
}

#[test]
fn low_and_narrow_filters_get_longer_to_settle() {
    assert_eq!(settle(&FLAT), Duration::from_secs_f32(SETTLE.0));
    let mut narrow = FLAT;
    narrow[1] = super::super::Band { hz: 30.0, db: 12.0, q: 6.0 };
    assert_eq!(settle(&narrow), Duration::from_secs_f32(SETTLE.1));
}

/// Turns a curve on, pulls at it and turns it off, on the output `XIQ_EQ_OUTPUT`
/// of the sound server the environment names: for listening to what comes out.
/// Never the session's own.
#[test]
#[ignore]
fn on_a_sound_server() {
    let Ok(output) = std::env::var("XIQ_EQ_OUTPUT") else { return };
    let begun = Instant::now();
    let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
    let tell = |what: &str| println!("{what} at {:.3}", begun.elapsed().as_secs_f32());
    let which = std::env::var("XIQ_EQ_CURVE").ok().and_then(|id| id.parse().ok()).unwrap_or(17);
    let bands = crate::services::eq::Equalizer::default().curve(which).unwrap().bands;
    let worker = Worker::start(Wishes::new()).unwrap();
    pause(500);
    tell("on");
    worker.wish(wished(&[(&output, bands)]));
    pause(2500);
    tell("pulled");
    for i in 0..90 {
        let mut all = bands;
        (all[2].db, all[2].hz) = (bands[2].db + i as f32 * 0.05, bands[2].hz + i as f32 * 4.0);
        worker.wish(wished(&[(&output, all)]));
        pause(16);
    }
    tell("still");
    pause(2500);
    tell("off");
    worker.wish(Wishes::new());
    pause(1500);
    tell("done");
}
