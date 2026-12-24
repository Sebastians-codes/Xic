//! Commits that wait change when things happen, never what comes of them:
//! the same random requests, once with commits that wait for a time and once
//! without, end in the same state. Seeded: a failure names its seed.
//!
//! `XIC_FUZZ_SESSIONS` runs more of them, `XIC_FUZZ_SEED` just one.

mod client;
#[path = "fuzz/dice.rs"]
#[allow(dead_code)]
mod dice;

use std::fmt::Write;
use std::time::Duration;

use client::{Shell, TestClient, Window, screen, settle};
use dice::Dice;
use wire::proto::{wl_region, wl_subsurface, wl_surface, xdg_surface, xdg_toplevel};
use xic::event_loop::EventLoop;

const SESSIONS: u64 = 150;
const STEPS: usize = 80;

/// Everything there is from the start, so that both runs name it alike.
struct Tree {
    window: Window,
    /// The window's surface and those below it, each under one before it.
    surfaces: Vec<u32>,
    parents: Vec<usize>,
    /// The `wl_subsurface` of each, if it has one now.
    subs: Vec<Option<u32>>,
    buffers: Vec<u32>,
    timers: Vec<u32>,
}

fn tree(c: &mut TestClient, server: &mut EventLoop, s: Shell) -> Tree {
    let timing = c.bound("wp_commit_timing_manager_v1");
    let window = c.open_window(server, s);
    let mut surfaces = vec![window.surface];
    let parents = vec![0, 0, 0, 1, 1];
    let mut subs = vec![None];
    for &parent in &parents[1..] {
        let surface = c.surface(s.graphics);
        subs.push(Some(c.subsurface(s.graphics, surface, surfaces[parent])));
        surfaces.push(surface);
    }
    let buffers = (0..6).map(|_| c.buffer(s.graphics)).collect();
    let timers = surfaces.iter().map(|&of| c.timer(timing, of)).collect();
    c.pump(server);
    Tree {
        window,
        surfaces,
        parents,
        subs,
        buffers,
        timers,
    }
}

/// One request, or a commit; `late` is what it waits for, if any do.
fn request(c: &mut TestClient, s: Shell, t: &mut Tree, dice: &mut Dice, late: Option<Duration>) {
    let at = dice.below(t.surfaces.len() as u64) as usize;
    let surface = t.surfaces[at];
    let [x, y] = [0; 2].map(|_| dice.below(40) as i32);
    let Window { xdg, toplevel, .. } = t.window;
    let other = t.surfaces[dice.below(t.surfaces.len() as u64) as usize];
    match dice.below(16) {
        0 | 1 => {
            // The window stays one: it is given another picture, not none.
            let some = at == 0 || !dice.one_in(4);
            let buffer = dice.of(&t.buffers);
            c.attach(surface, some.then_some(buffer));
        }
        2 => c.send(|out| wl_surface::req::set_buffer_scale(out, surface, 1 + x % 2)),
        3 => c.send(|out| wl_surface::req::set_buffer_transform(out, surface, x % 8)),
        4 => c.send(|out| wl_surface::req::damage_buffer(out, surface, x, y, 2, 2)),
        5 => {
            let region = c.region(s.graphics);
            c.send(|out| {
                wl_region::req::add(out, region, x, y, 5, 5)?;
                wl_surface::req::set_input_region(out, surface, Some(region))
            });
        }
        6 => _ = c.frame(surface),
        7 => match at {
            0 => c.send(|out| xdg_toplevel::req::set_min_size(out, toplevel, x, y)),
            _ => c.send(|out| wl_surface::req::offset(out, surface, x, y)),
        },
        8 if at == 0 => {
            c.send(|out| xdg_surface::req::set_window_geometry(out, xdg, x, y, 3, 3));
        }
        8 | 9 => below(c, s, t, (at, other), dice),
        _ => {
            if let Some(time) = late {
                c.timestamp(t.timers[at], time);
            }
            c.commit(surface);
        }
    }
}

/// Something of a subsurface's place in the tree.
fn below(c: &mut TestClient, s: Shell, t: &mut Tree, (at, other): (usize, u32), dice: &mut Dice) {
    if at == 0 {
        return;
    }
    let (surface, parent) = (t.surfaces[at], t.surfaces[t.parents[at]]);
    let [x, y] = [0; 2].map(|_| dice.below(40) as i32);
    let what = dice.below(7);
    let Some(sub) = t.subs[at] else {
        t.subs[at] = Some(c.subsurface(s.graphics, surface, parent));
        return;
    };
    // Only next to its parent or a sibling: anything else is an error.
    let beside = t.surfaces.iter().position(|&o| o == other).unwrap();
    let sibling = beside > 0 && t.parents[beside] == t.parents[at] && t.subs[beside].is_some();
    let next_to = (other != surface && (other == parent || sibling)).then_some(other);
    match (what, next_to) {
        (0, Some(other)) => c.send(|out| wl_subsurface::req::place_above(out, sub, other)),
        (1, Some(other)) => c.send(|out| wl_subsurface::req::place_below(out, sub, other)),
        (2, _) => c.send(|out| wl_subsurface::req::set_sync(out, sub)),
        (3, _) => c.send(|out| wl_subsurface::req::set_desync(out, sub)),
        (4, _) => {
            c.send(|out| wl_subsurface::req::destroy(out, sub));
            t.subs[at] = None;
        }
        _ => c.send(|out| wl_subsurface::req::set_position(out, sub, x, y)),
    }
}

/// The steps of a session, each by what its dice are thrown with.
fn steps(seed: u64) -> Vec<u64> {
    let mut dice = Dice::new(seed);
    (0..STEPS).map(|_| 1 + dice.below(1 << 40)).collect()
}

/// What came of them, and the most commits that waited at once.
fn played(steps: &[u64], waits: bool) -> (String, usize) {
    let mut server = screen();
    let mut c = TestClient::connect(&mut server);
    c.get_registry();
    c.roundtrip(&mut server);
    let s = c.shell();
    let mut t = tree(&mut c, &mut server, s);
    let mut most = 0;
    for &step in steps {
        // Thrown in both runs, so that the rest is the same.
        let mut dice = Dice::new(step);
        let (late, time) = (dice.one_in(2), Duration::from_millis(dice.below(200)));
        let (pass, by) = (dice.one_in(6), Duration::from_millis(dice.below(30)));
        let late = (late && waits).then_some(time);
        request(&mut c, s, &mut t, &mut dice, late);
        // Nothing is read, so that ids come round again in neither run.
        c.conn.flush().unwrap();
        settle(&mut server);
        most = most.max(c.waiting(&server));
        if pass {
            server.advance(by);
        }
    }
    // All that is left to commit, so that what is in effect is all there is.
    for &surface in t.surfaces.iter().rev() {
        c.commit(surface);
    }
    c.conn.flush().unwrap();
    settle(&mut server);
    server.advance(Duration::from_secs(1));
    settle(&mut server);
    assert_eq!(c.waiting(&server), 0);
    let mut end = String::new();
    if let Some(client) = server.server().client(c.id) {
        for (_, surface) in client.resources.surfaces.iter() {
            let place = (surface.role, surface.link, &surface.stack);
            writeln!(end, "{} {place:?}", surface.object).unwrap();
            writeln!(end, "{:#?}", surface.current).unwrap();
        }
        for (_, xdg) in client.resources.shell.iter() {
            writeln!(end, "{:?} {:?} {:?}", xdg.geometry, xdg.asked, xdg.kind).unwrap();
        }
    }
    c.pump(&mut server);
    writeln!(end, "{:?}", c.error()).unwrap();
    (end, most)
}

/// The first line that differs.
fn difference(steps: &[u64]) -> Option<(String, String)> {
    let (at_once, later) = (played(steps, false).0, played(steps, true).0);
    let mut lines = at_once.lines().zip(later.lines());
    let differs = lines.find(|(a, b)| a != b);
    differs.map(|(a, b)| (a.to_owned(), b.to_owned()))
}

/// The same difference with as few steps as can be.
fn shrunk(mut steps: Vec<u64>) -> Vec<u64> {
    let mut at = 0;
    while at < steps.len() {
        let mut fewer = steps.clone();
        fewer.remove(at);
        match difference(&fewer) {
            Some(_) => (steps, at) = (fewer, 0),
            None => at += 1,
        }
    }
    steps
}

#[test]
fn commits_that_wait_end_in_the_same_state_as_those_that_do_not() {
    let asked = |name: &str| std::env::var(name).ok()?.parse::<u64>().ok();
    let seeds = match asked("XIC_FUZZ_SEED") {
        Some(seed) => seed..seed + 1,
        None => 1..1 + asked("XIC_FUZZ_SESSIONS").unwrap_or(SESSIONS),
    };
    let (mut waited, mut ended, all) = (0, 0, seeds.clone().count());
    for seed in seeds {
        let steps = steps(seed);
        let ((at_once, none), (later, most)) = (played(&steps, false), played(&steps, true));
        assert_eq!(none, 0);
        if at_once != later {
            let steps = shrunk(steps);
            let differs = difference(&steps);
            panic!("seed {seed}, by {steps:?}: {differs:?}");
        }
        waited += usize::from(most > 1);
        ended += usize::from(!at_once.ends_with("None\n"));
    }
    // It has to be about something.
    let enough = waited * 2 > all && ended * 10 < all;
    assert!(all == 1 || enough, "{waited} waited, {ended} ended");
}
