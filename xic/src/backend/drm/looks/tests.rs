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

const fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

const fn ms(ms: u64) -> Duration {
    Duration::from_millis(ms)
}

/// Plays messages at `at`, in order, doing what is due when it is, each
/// probe finding all as it was and a display `refused` or not.
fn played(at: &[Duration], until: Duration, refused: bool) -> Vec<(Duration, Due)> {
    let (mut owed, mut done) = (Owed::default(), Vec::new());
    let mut messages = at.iter().copied().peekable();
    loop {
        let next = messages.peek().copied();
        match owed.due(false).filter(|&due| next.is_none_or(|n| due <= n)) {
            Some(due) if due <= until => {
                let what = owed.take(due, false).expect("it is due");
                let why = match what {
                    Due::Probe => Why::Message,
                    Due::Test => Why::Later,
                };
                owed.looked(why, due, &[7], &[7], refused);
                done.push((due, what));
            }
            _ => match messages.next() {
                Some(message) => owed.message(message),
                None => return done,
            },
        }
    }
}

/// How long a probe of the user's three monitors takes.
const PROBE: Duration = ms(400);

/// How long one connector's detect takes, and how long the gap stays seen.
const DETECT: Duration = ms(130);
const GAP: Duration = ms(120);

/// The user's dark monitor: every 7.5 s it drops for a moment and says so.
/// A probe asks the connectors one after another, and the monitor's is not
/// the first of them: only a detect begun in the gap sees it, from round
/// `first` on; let go and found
/// again it is set anew, which ends the rounds if that `helps`. When the
/// probes began, and the round that ended it.
fn dark(rounds: u64, first: u64, helps: bool) -> Dark {
    let (mut owed, mut probes) = (Owed::default(), Vec::new());
    let (mut shown, mut seen, mut running) = (true, true, None);
    let mut sets = 0;
    let mut messages: Vec<Duration> = cycle(rounds);
    let (mut now, mut ended) = (Duration::ZERO, None);
    while now < ms(rounds * 7500) {
        while messages.first().is_some_and(|&at| at <= now) {
            messages.remove(0);
            owed.message(now);
        }
        if running.is_some_and(|done| done <= now) {
            running = None;
            let there: &[u32] = if seen { &[7] } else { &[] };
            owed.looked(
                Why::Message,
                now,
                if shown { &[7] } else { &[] },
                there,
                false,
            );
            let held = !seen && owed.held().next().is_some();
            // Found again, it is set anew.
            sets += usize::from(!shown && seen);
            if !shown && seen && helps && ended.is_none() {
                ended = Some(now.as_millis() as u64 / 7500);
                messages.clear();
            }
            if shown != seen && !held {
                // The kernel says of each change.
                owed.message(now);
            }
            shown = seen || held;
        }
        if owed.take(now, running.is_some()) == Some(Due::Probe) {
            let mut asked = [3, 7, 9];
            order(&mut asked, &[3, 7, 9], owed.round());
            let before = asked.iter().position(|&c| c == 7).expect("it is asked");
            let begins = now + DETECT * before as u32;
            let (round, within) = (now.as_millis() as u64 / 7500, begins.as_millis() % 7500);
            seen = !(within < GAP.as_millis() && round >= first && ended.is_none());
            running = Some(now + PROBE);
            probes.push(now);
        }
        now += ms(100);
    }
    Dark {
        probes,
        ended,
        sets,
    }
}

struct Dark {
    probes: Vec<Duration>,
    ended: Option<u64>,
    sets: usize,
}

/// What a monitor with no input sent on the user's machine: one message, two
/// more 0.6 s later, then 6.9 s of nothing.
fn cycle(times: u64) -> Vec<Duration> {
    let burst = |n: u64| [0, 600, 600].map(|at| ms(n * 7500 + at));
    (0..times).flat_map(burst).collect()
}

fn probes(done: &[(Duration, Due)]) -> Vec<Duration> {
    let probe = done.iter().filter(|(_, what)| *what == Due::Probe);
    probe.map(|&(at, _)| at).collect()
}

#[test]
fn accepts_a_probe_at_once_for_a_message_after_quiet() {
    let done = played(&[secs(10), secs(200)], secs(300), false);
    assert_eq!(probes(&done), [secs(10), secs(200)]);
}

#[test]
fn accepts_an_end_of_the_rounds_where_the_first_probe_sees_the_gap() {
    let Dark {
        probes,
        ended,
        sets,
    } = dark(8, 0, true);
    // Within as many rounds as there are monitors shown.
    assert_eq!(sets, 1);
    assert!(ended.is_some_and(|round| round < 3), "{ended:?}");
    assert_eq!(probes[0], Duration::ZERO);
    assert!(probes.len() <= 8, "{probes:?}");
}

#[test]
fn accepts_a_new_try_each_round_until_a_probe_sees_the_gap() {
    let Dark {
        probes,
        ended,
        sets,
    } = dark(8, 2, true);
    assert_eq!(sets, 1);
    assert!(
        ended.is_some_and(|round| (2..5).contains(&round)),
        "{ended:?}"
    );
    for round in 0..3 {
        assert!(probes.contains(&ms(round * 7500)), "{probes:?}");
    }
}

#[test]
fn accepts_two_probes_a_round_where_none_ever_sees_it() {
    // The first message at once, and one after the last.
    let Dark {
        probes,
        ended,
        sets,
    } = dark(8, 99, true);
    assert_eq!((ended, sets), (None, 0));
    assert_eq!(probes.len(), 16, "{probes:?}");
    assert!((0..8).all(|round| probes.contains(&ms(round * 7500))));
}

#[test]
fn rejects_eager_probes_of_a_display_that_new_mode_sets_do_not_help() {
    // Ten minutes: gone and back three times, then held and rarely looked at.
    let Dark { probes, sets, .. } = dark(80, 0, false);
    assert_eq!(sets, usize::from(SETS));
    assert!(probes.len() <= 30, "{probes:?}");
}

#[test]
fn accepts_a_probe_soon_after_another_display_comes_on_in_a_cycle() {
    for on in [4000, 5000, 6900] {
        let mut messages = cycle(8);
        let on = ms(5 * 7500 + on);
        messages.push(on);
        messages.sort();
        let probes = probes(&played(&messages, secs(60), false));
        assert!(probes.contains(&on), "{probes:?}");
    }
}

#[test]
fn rejects_a_second_probe_while_one_runs() {
    let mut owed = Owed::default();
    owed.message(secs(10));
    assert_eq!(owed.due(true), None);
    assert_eq!(owed.take(secs(10), true), None);
    assert_eq!(owed.take(secs(10), false), Some(Due::Probe));
}

#[test]
fn accepts_three_later_tests_after_the_only_message() {
    let done = played(&[secs(10)], secs(60), true);
    let tests = [12, 15, 25].map(|s| (secs(s), Due::Test));
    assert_eq!(done, [&[(secs(10), Due::Probe)][..], &tests].concat());
}

#[test]
fn rejects_tests_without_end_of_a_display_refused_all_through_the_cycle() {
    // A minute holds two series of three tests.
    let done = played(&cycle(8), secs(60), true);
    let tests = done.iter().filter(|(_, what)| *what == Due::Test);
    assert_eq!(tests.count(), 6);
}

#[test]
fn accepts_a_probe_of_its_own_once_the_display_is_ours_again() {
    let mut owed = Owed::default();
    owed.message(secs(9));
    owed.looked(Why::Message, secs(10), &[], &[], true);
    owed.looked(Why::Back, secs(11), &[], &[], false);
    assert_eq!(owed.due(false), Some(secs(11)));
    // A change of what is wanted asks for none.
    let mut owed = Owed::default();
    owed.looked(Why::Wanted, secs(12), &[7], &[], false);
    assert_eq!(owed.due(false), None);
}

#[test]
fn one_that_shows_has_its_tries_forgotten() {
    let mut all = given_up(7);
    for _ in 0..AGAIN {
        all.let_back(7);
        all.shows(7);
        all.give_up(7);
    }
    assert!(all.may_try(7));
    // One left alone shows nothing.
    all.shows(7);
    assert!(all.holds(7));
}

#[test]
fn accepts_letting_a_held_display_go_once_its_messages_stop() {
    let mut owed = Owed::default();
    for n in 0..=u64::from(SETS) {
        owed.message(secs(n * 8));
        owed.looked(Why::Message, secs(n * 8), &[7], &[], false);
        assert_eq!(owed.held().count(), usize::from(n == u64::from(SETS)));
        owed.looked(Why::Message, secs(n * 8 + 1), &[7], &[7], false);
    }
    owed.message(secs(40));
    owed.looked(Why::Message, secs(40), &[7], &[], false);
    assert_eq!(owed.held().collect::<Vec<_>>(), [7]);
    // Unplugged: no more is said, and a last probe finds it gone.
    assert_eq!(owed.take(secs(70), false), Some(Due::Probe));
    owed.looked(Why::Message, secs(70), &[7], &[], false);
    assert_eq!(owed.held().count(), 0);
}

#[test]
fn accepts_tests_of_a_display_given_up_with_no_message() {
    // As at startup: the probe finds all well, then commits are refused.
    let mut owed = Owed::default();
    owed.message(ms(400));
    assert_eq!(owed.take(ms(400), false), Some(Due::Probe));
    owed.looked(Why::Message, ms(800), &[7], &[7], false);
    owed.looked(Why::Wanted, ms(1900), &[7], &[7], true);
    assert_eq!(owed.take(ms(3900), false), Some(Due::Test));
}

#[test]
fn accepts_one_probe_a_moment_after_a_display_is_lit_again() {
    let mut owed = Owed::default();
    owed.lit(secs(100));
    assert_eq!(owed.due(false), Some(secs(100) + WAKING));
    // A message meanwhile does not wait for it.
    owed.message(secs(101));
    assert_eq!(owed.take(secs(101), false), Some(Due::Probe));
    assert_eq!(owed.due(false), None);
}

/// (connector, CRTC, mode)
type Way = (u32, u32, u8);

fn kept(mut found: Vec<Way>, stay: &[Way]) -> Vec<Way> {
    hold(&mut found, stay.iter().copied(), |w| (w.0, w.1));
    found.sort();
    found
}

#[test]
fn accepts_a_screen_that_stays_whatever_is_found_on_it() {
    // Gone, and there with another mode.
    assert_eq!(kept(vec![(3, 0, 1)], &[(7, 1, 2)]), [(3, 0, 1), (7, 1, 2)]);
    assert_eq!(kept(vec![(7, 1, 5)], &[(7, 1, 2)]), [(7, 1, 2)]);
}

#[test]
fn rejects_a_screen_whose_crtc_another_display_needs() {
    assert_eq!(kept(vec![(3, 1, 1)], &[(7, 1, 2)]), [(3, 1, 1)]);
}

#[test]
fn accepts_each_shown_connector_first_in_turn() {
    let first = |round| {
        let mut ids = [1, 3, 7, 9];
        order(&mut ids, &[3, 7, 9], round);
        ids[0]
    };
    assert_eq!([0, 1, 2, 3].map(first), [3, 7, 9, 3]);
    let mut ids = [1, 3];
    order(&mut ids, &[], 5);
    assert_eq!(ids, [1, 3]);
}

#[test]
fn a_round_is_a_burst_of_messages() {
    let mut owed = Owed::default();
    let rounds = cycle(3).into_iter().map(|at| {
        owed.message(at);
        owed.round()
    });
    assert_eq!(rounds.collect::<Vec<_>>(), [0, 0, 0, 1, 1, 1, 2, 2, 2]);
}
