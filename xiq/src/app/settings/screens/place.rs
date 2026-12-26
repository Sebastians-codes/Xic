//! Where screens go when one is let go somewhere: beside another, so that the
//! pointer gets from each to the next, and none over another. And what xic's
//! settings of them are written as. Pure.

use super::super::monitors::canvas::MonRect;

/// The scales offered, in 120ths.
pub const SCALES: [u32; 7] = [120, 150, 180, 210, 240, 300, 360];

fn over(a: &MonRect, b: &MonRect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

/// Whether the pointer gets from one to the other.
fn touch(a: &MonRect, b: &MonRect) -> bool {
    let beside = (a.right() == b.x || b.right() == a.x) && a.y < b.bottom() && b.y < a.bottom();
    let below = (a.bottom() == b.y || b.bottom() == a.y) && a.x < b.right() && b.x < a.right();
    beside || below
}

/// Along an edge `long` px long that begins at `at`: `v` for something `own`
/// long, a quarter of the shorter one kept beside it, in line with either end
/// or the middle if it is within `near` of that.
fn along(v: i32, own: i32, (at, long): (i32, i32), near: i32) -> i32 {
    let kept = (own.min(long) / 4).max(1);
    let v = v.clamp(at - own + kept, at + long - kept);
    let lines = [at, at + long - own, at + (long - own) / 2];
    let nearest = lines.into_iter().min_by_key(|l| (l - v).abs()).unwrap_or(v);
    if (nearest - v).abs() <= near { nearest } else { v }
}

/// Where a screen let go at `r` stands: beside the nearest of `others` that
/// leaves room for it.
pub fn land(r: MonRect, others: &[MonRect], near: i32) -> MonRect {
    let (w, h) = (r.w as i32, r.h as i32);
    let sides = others.iter().flat_map(|o| {
        let (ow, oh) = (o.w as i32, o.h as i32);
        let (x, y) = (along(r.x, w, (o.x, ow), near), along(r.y, h, (o.y, oh), near));
        [(o.x - w, y), (o.right(), y), (x, o.y - h), (x, o.bottom())]
    });
    let free = sides.map(|(x, y)| MonRect { x, y, ..r }).filter(|at| !others.iter().any(|o| over(at, o)));
    let far = |at: &MonRect| i64::from(at.x - r.x).pow(2) + i64::from(at.y - r.y).pow(2);
    let last = others.iter().max_by_key(|o| o.right());
    free.min_by_key(far).or_else(|| last.map(|o| MonRect { x: o.right(), y: o.y, ..r })).unwrap_or(r)
}

/// Brings those that the pointer does not get to from `all[first]`, or that
/// are over another, to where it does; the others stay.
pub fn gather(all: &mut [MonRect], first: usize) {
    let Some(&start) = all.get(first) else { return };
    let mut there = vec![start];
    let mut left: Vec<usize> = (0..all.len()).filter(|&i| i != first).collect();
    while !left.is_empty() {
        let fine = |&i: &usize| there.iter().any(|t| touch(t, &all[i])) && !there.iter().any(|t| over(t, &all[i]));
        let far = |i: usize| {
            let at = land(all[i], &there, 0);
            i64::from(at.x - all[i].x).pow(2) + i64::from(at.y - all[i].y).pow(2)
        };
        let k = left.iter().position(fine).or_else(|| (0..left.len()).min_by_key(|&k| far(left[k]))).unwrap_or(0);
        let i = left.remove(k);
        if !fine(&i) {
            all[i] = land(all[i], &there, 0);
        }
        there.push(all[i]);
    }
}

/// A screen as xic is told of it: its connector, and what it is called in the
/// settings, which is the same on any port if that can be.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Named {
    pub connector: String,
    pub key: String,
}

/// What each is called in xic's settings: by make, model and serial, but for
/// ones that are alike or have none.
pub fn named(screens: &[(&str, &str)]) -> Vec<Named> {
    let alike = |id: &str| screens.iter().filter(|(_, other)| *other == id).count() > 1;
    let key = |connector: &str, id: &str| {
        let good = !id.is_empty() && id.trim() == id && !id.contains([';', '@']) && !alike(id);
        if good { id.to_string() } else { connector.to_string() }
    };
    screens.iter().map(|(connector, id)| Named { connector: connector.to_string(), key: key(connector, id) }).collect()
}

/// NAME@WHAT parted by `;`; nothing for `auto`.
fn read(value: &str) -> Vec<(String, String)> {
    value.split(';').filter_map(|one| one.rsplit_once('@')).map(|(name, what)| (name.trim().to_string(), what.trim().to_string())).collect()
}

/// (As xic writes it, to know its own again.)
fn write(all: Vec<(String, String)>) -> String {
    if all.is_empty() {
        return "auto".into();
    }
    all.into_iter().map(|(name, what)| format!("{name}@{what}")).collect::<Vec<_>>().join("; ")
}

/// The setting `was` with these screens where they are now, each at its scale;
/// those that are not there now keep their places.
pub fn placed(was: &str, all: &[(&Named, MonRect, u32)]) -> String {
    let here = |name: &str| all.iter().any(|(n, ..)| n.key == name || n.connector == name);
    let mut said: Vec<_> = read(was).into_iter().filter(|(name, _)| !here(name)).collect();
    said.extend(all.iter().map(|(n, r, scale)| (n.key.clone(), format!("{},{}*{}", r.x, r.y, f64::from(*scale) / 120.0))));
    write(said)
}

/// The setting `was` with that workspace on that screen.
pub fn brought(was: &str, workspace: &str, to: &Named) -> String {
    let mut all: Vec<(String, Vec<String>)> = read(was)
        .into_iter()
        .map(|(name, what)| (name, what.split(',').map(|w| w.trim().to_string()).filter(|w| w != workspace).collect()))
        .collect();
    let at = all.iter().position(|(name, _)| *name == to.key || *name == to.connector).unwrap_or_else(|| {
        all.push((to.key.clone(), Vec::new()));
        all.len() - 1
    });
    all[at].1.push(workspace.to_string());
    all[at].1.sort_by_key(|w| (w.parse::<u32>().unwrap_or(u32::MAX), w.clone()));
    all.retain(|(_, w)| !w.is_empty());
    write(all.into_iter().map(|(name, w)| (name, w.join(","))).collect())
}

/// The setting `was` with that screen at this size and rate, or at none that
/// was chosen.
pub fn moded(was: &str, screen: &Named, to: Option<((u32, u32), i32)>) -> String {
    let mut all = read(was);
    all.retain(|(name, _)| !names(name, screen));
    let what = to.map(|((w, h), rate)| format!("{w}x{h}:{}", f64::from(rate) / 1000.0));
    all.extend(what.map(|what| (screen.key.clone(), what)));
    write(all)
}

/// Whether that setting names this screen.
pub fn names(value: &str, screen: &Named) -> bool {
    value == screen.key || value == screen.connector
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn r(x: i32, y: i32, w: u32, h: u32) -> MonRect {
        MonRect { x, y, w, h }
    }

    fn at(m: MonRect) -> (i32, i32) {
        (m.x, m.y)
    }

    #[test]
    fn a_screen_let_go_anywhere_stands_beside_another() {
        let panel = [r(0, 0, 2560, 1600)];
        let mon = |x, y| at(land(r(x, y, 1920, 1080), &panel, 60));
        assert_eq!(mon(2700, 300), (2560, 260), "the middles are near each other");
        assert_eq!(mon(2700, 40), (2560, 0), "or the tops");
        assert_eq!(mon(2700, 130), (2560, 130), "or neither");
        assert_eq!(mon(-1200, 700), (-1920, 700), "out at the nearest side");
        assert_eq!(mon(350, -1300), (320, -1080));
        // However far off, the pointer still gets there.
        for (x, y) in [(9000, 9000), (-9000, 0), (0, -9000), (700, 500)] {
            let to = land(r(x, y, 1920, 1080), &panel, 60);
            assert!(touch(&to, &panel[0]) && !over(&to, &panel[0]), "{to:?}");
        }
        assert_eq!(at(land(r(5, 6, 10, 10), &[], 60)), (5, 6), "alone it is where it is");
    }

    #[test]
    fn a_screen_never_lands_over_another() {
        // A row of three with one dropped on the middle one.
        let row = [r(0, 0, 100, 100), r(100, 0, 100, 100), r(200, 0, 100, 100)];
        for x in (-150..350).step_by(7) {
            let to = land(r(x, 20, 100, 100), &row, 10);
            assert!(!row.iter().any(|o| over(&to, o)) && row.iter().any(|o| touch(&to, o)), "{x}: {to:?}");
        }
    }

    #[test]
    fn the_ones_left_behind_come_along() {
        // The middle of a row of three goes on top of the first.
        let mut all = [r(0, 0, 100, 100), r(0, -100, 100, 100), r(200, 0, 100, 100)];
        gather(&mut all, 1);
        assert_eq!(all.map(at), [(0, 0), (0, -100), (100, 0)]);
        // One grown over its neighbour, which gives way.
        let mut all = [r(0, 0, 150, 150), r(100, 0, 100, 100)];
        gather(&mut all, 0);
        assert_eq!(all.map(at), [(0, 0), (150, 0)]);
        // What is fine already stays.
        let mut all = [r(0, 0, 100, 100), r(100, 30, 100, 100), r(30, 100, 60, 60)];
        let was = all;
        gather(&mut all, 2);
        assert_eq!(all, was);
    }

    #[test]
    fn a_screen_has_the_same_name_on_any_port_if_it_is_the_only_such() {
        let keys = |all: &[(&str, &str)]| named(all).into_iter().map(|n| n.key).collect::<Vec<_>>();
        assert_eq!(keys(&[("eDP-1", "AU 1 2"), ("DP-1", "Dell 5 A")]), ["AU 1 2", "Dell 5 A"]);
        assert_eq!(keys(&[("DP-1", "Dell"), ("DP-2", "Dell"), ("DP-3", ""), ("DP-4", "a;b")]), ["DP-1", "DP-2", "DP-3", "DP-4"]);
    }

    #[test]
    fn what_is_said_of_screens_that_are_away_is_kept() {
        let all = named(&[("eDP-2", "AU 1 2"), ("HDMI-A-1", "Asus 27 F9")]);
        let said = placed("auto", &[(&all[0], r(0, 0, 1, 1), 150), (&all[1], r(-1920, 40, 1, 1), 120)]);
        assert_eq!(said, "AU 1 2@0,0*1.25; Asus 27 F9@-1920,40*1");
        let said = placed("Desk X@5,5*1; HDMI-A-1@0,0*2", &[(&all[1], r(7, 8, 1, 1), 180)]);
        assert_eq!(said, "Desk X@5,5*1; Asus 27 F9@7,8*1.5");
    }

    #[test]
    fn a_size_and_rate_is_of_one_screen_and_the_others_keep_theirs() {
        let all = named(&[("eDP-2", "AU 1 2"), ("HDMI-A-1", "Asus 27 F9")]);
        let one = moded("Desk X@800x600:60", &all[1], Some(((1920, 1080), 143_981)));
        assert_eq!(one, "Desk X@800x600:60; Asus 27 F9@1920x1080:143.981");
        let again = moded("HDMI-A-1@1920x1080:60", &all[1], Some(((1280, 720), 60_000)));
        assert_eq!(again, "Asus 27 F9@1280x720:60");
        assert_eq!(moded(&again, &all[1], None), "auto");
        assert_eq!(moded(&one, &all[0], None), one);
    }

    #[test]
    fn a_workspace_is_on_one_screen() {
        let all = named(&[("eDP-2", "AU 1 2"), ("HDMI-A-1", "Asus 27 F9")]);
        let one = brought("auto", "3", &all[1]);
        assert_eq!(one, "Asus 27 F9@3");
        let two = brought(&one, "10", &all[1]);
        assert_eq!(brought(&two, "1", &all[1]), "Asus 27 F9@1,3,10");
        assert_eq!(brought(&two, "3", &all[0]), "Asus 27 F9@10; AU 1 2@3");
        assert_eq!(brought(&one, "3", &all[0]), "AU 1 2@3");
    }
}
