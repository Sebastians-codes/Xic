//! What the user chose of the monitors: where each lies, which is the primary
//! one and which workspaces belong to which. A monitor is named by its
//! connector, or by its make, model and serial, which stay the same on
//! another port. Pure.

use layout::{MonitorName, Point, Rect};

use crate::config;
use crate::desktop::fades::{Colours, Ring};
use crate::desktop::settings::colour;
use crate::render::scale;

/// Further out than any monitors reach side by side.
const FAR: i32 = 32_767;
/// More than any machine drives.
const MOST: usize = 16;
/// What stands for nothing chosen: as the config has it.
const AUTO: &str = "auto";

/// Where a monitor lies, and the scale it has there, in 120ths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Put {
    pub name: String,
    pub at: Point,
    pub scale: u32,
}

/// The workspaces, counted from 0, that belong to a monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Homes {
    pub name: String,
    pub workspaces: Vec<usize>,
}

/// The accents a monitor's programs may mark things with, `0xRRGGBB`: the one in use there, and
/// two more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accents {
    pub connector: String,
    pub colours: [u32; 3],
}

/// Whether the user means this monitor by `name`.
pub fn means(name: &str, monitor: &MonitorName) -> bool {
    name == monitor.connector || name == monitor.id.to_string()
}

/// The one of `all` named after this monitor: by its connector rather than by
/// what it shares with one alike.
pub fn of<'a, T>(all: &'a [T], name: impl Fn(&T) -> &str, monitor: &MonitorName) -> Option<&'a T> {
    let exact = all.iter().find(|one| name(one) == monitor.connector);
    exact.or_else(|| all.iter().find(|one| means(name(one), monitor)))
}

/// What a value says of each monitor, as NAME@WHAT parted by `;`; nothing of
/// any for `auto`. `None` if it says nothing of one, or two things.
pub(in crate::desktop) fn each<T>(
    value: &str,
    read: impl Fn(&str, &str) -> Option<T>,
) -> Option<Vec<T>> {
    if value == AUTO {
        return Some(Vec::new());
    }
    let mut names = Vec::new();
    let mut all = Vec::new();
    for one in value.split(';') {
        let (name, what) = one.rsplit_once('@')?;
        let name = read_name(name)?;
        if names.contains(&name) || names.len() == MOST {
            return None;
        }
        all.push(read(&name, what.trim())?);
        names.push(name);
    }
    Some(all)
}

/// The same back; `auto` if nothing was chosen.
pub(in crate::desktop) fn shown(each: impl Iterator<Item = String>) -> String {
    let all: Vec<String> = each.collect();
    if all.is_empty() {
        return AUTO.to_owned();
    }
    all.join("; ")
}

fn read_name(name: &str) -> Option<String> {
    let name = name.trim();
    let fits = !name.is_empty() && !name.contains(';');
    fits.then(|| name.to_owned())
}

/// A scale to the nearest 120th.
pub fn read_scale(value: &str) -> Option<u32> {
    let asked: f64 = value.parse().ok()?;
    let steps = (asked * f64::from(scale::ONE)).round();
    let fits = (f64::from(scale::ONE)..=f64::from(scale::MOST)).contains(&steps);
    fits.then_some(steps as u32)
}

/// NAME@X,Y, or NAME@X,Y*SCALE.
pub fn read_places(value: &str) -> Option<Vec<Put>> {
    each(value, |name, what| {
        let (at, size) = what.split_once('*').unwrap_or((what, "1"));
        let (x, y) = at.split_once(',')?;
        let far = |v: &str| {
            let v: i32 = v.trim().parse().ok()?;
            (-FAR..=FAR).contains(&v).then_some(v)
        };
        Some(Put {
            name: name.to_owned(),
            at: Point {
                x: far(x)?,
                y: far(y)?,
            },
            scale: read_scale(size.trim())?,
        })
    })
}

pub fn show_places(all: &[Put]) -> String {
    shown(all.iter().map(|p| {
        let scale = f64::from(p.scale) / f64::from(scale::ONE);
        format!("{}@{},{}*{scale}", p.name, p.at.x, p.at.y)
    }))
}

/// CONNECTOR@RRGGBB,RRGGBB: the two ends of its ring, or CONNECTOR@RRGGBB,RRGGBB,RRGGBB with
/// what it passes half way between them.
pub fn read_rings(value: &str) -> Option<Vec<Ring>> {
    each(value, |connector, what| {
        let all = what.split(',').map(|one| colour(one.trim()));
        let (from, middle, end) = match all.collect::<Option<Vec<_>>>()?[..] {
            [from, end] => (from, None, end),
            [from, middle, end] => (from, Some(middle), end),
            _ => return None,
        };
        Some(Ring {
            connector: connector.to_owned(),
            colours: Colours { from, middle, end },
        })
    })
}

pub fn show_rings<'a>(all: impl Iterator<Item = &'a Ring>) -> String {
    shown(all.map(|r| {
        let Colours { from, middle, end } = r.colours;
        let middle = middle.map_or(String::new(), |middle| format!("{middle:06x},"));
        format!("{}@{from:06x},{middle}{end:06x}", r.connector)
    }))
}

/// CONNECTOR@RRGGBB,RRGGBB,RRGGBB: the accent in use on it, and two more.
pub fn read_accents(value: &str) -> Option<Vec<Accents>> {
    each(value, |connector, what| {
        let all = what.split(',').map(|one| colour(one.trim()));
        Some(Accents {
            connector: connector.to_owned(),
            colours: all.collect::<Option<Vec<_>>>()?.try_into().ok()?,
        })
    })
}

pub fn show_accents(all: &[Accents]) -> String {
    shown(all.iter().map(|a| {
        let [main, second, third] = a.colours;
        format!("{}@{main:06x},{second:06x},{third:06x}", a.connector)
    }))
}

/// A monitor's name, or `Some(None)` for the config's.
pub fn read_primary(value: &str) -> Option<Option<String>> {
    match value {
        AUTO => Some(None),
        name => read_name(name).map(Some),
    }
}

pub fn show_primary(name: Option<&str>) -> String {
    name.unwrap_or(AUTO).to_owned()
}

/// NAME@1,2,3, each workspace of the config's once at most.
pub fn read_homes(value: &str) -> Option<Vec<Homes>> {
    let declared = |name: &str| config::WORKSPACES.iter().position(|w| w.0 == name);
    let all = each(value, |name, what| {
        let workspaces = what.split(',').map(|one| declared(one.trim()));
        Some(Homes {
            name: name.to_owned(),
            workspaces: workspaces.collect::<Option<_>>()?,
        })
    })?;
    let mut seen = [false; config::WORKSPACES.len()];
    let mut each = all.iter().flat_map(|h| &h.workspaces);
    let once = each.all(|&at| !std::mem::replace(&mut seen[at], true));
    once.then_some(all)
}

pub fn show_homes(all: &[Homes]) -> String {
    shown(all.iter().map(|h| {
        let names = h.workspaces.iter().map(|&at| config::WORKSPACES[at].0);
        format!("{}@{}", h.name, names.collect::<Vec<_>>().join(","))
    }))
}

/// Where each of `all` lies so that none is over another, those the user
/// placed first: one that would be over any before it goes right of them all.
pub fn apart(all: &[(Rect, bool)]) -> Vec<Point> {
    let mut order: Vec<usize> = (0..all.len()).collect();
    order.sort_by_key(|&at| !all[at].1);
    let mut lie: Vec<Rect> = all.iter().map(|m| m.0).collect();
    for (nth, &at) in order.iter().enumerate() {
        let before = || order[..nth].iter().map(|&other| lie[other]);
        if before().any(|other| other.intersects(&lie[at]))
            && let Some(last) = before().max_by_key(Rect::right)
        {
            lie[at].loc = beside(last);
        }
    }
    lie.iter().map(|r| r.loc).collect()
}

/// Right of a monitor, at its top.
pub fn beside(last: Rect) -> Point {
    Point {
        x: last.right(),
        y: last.loc.y,
    }
}

#[cfg(test)]
mod tests {
    use layout::MonitorId;

    use super::*;

    fn on(serial: &str, connector: &str) -> MonitorName {
        MonitorName {
            id: MonitorId::new("Make", "One 24", serial),
            connector: connector.to_owned(),
        }
    }

    #[test]
    fn accepts_places_by_connector_or_identity_and_shows_them_alike() {
        let given = "eDP-1@0,0*1.25;Make One 24 A@ -1920, 40";
        let all = read_places(given).expect("both are places");
        assert_eq!((all[0].at, all[0].scale), (Point { x: 0, y: 0 }, 150));
        assert_eq!((all[1].at.x, all[1].at.y, all[1].scale), (-1920, 40, 120));
        let told = show_places(&all);
        assert_eq!(told, "eDP-1@0,0*1.25; Make One 24 A@-1920,40*1");
        assert_eq!(read_places(&told), Some(all));
        assert_eq!(read_places("auto"), Some(Vec::new()));
        assert_eq!(show_places(&[]), "auto");
    }

    #[test]
    fn accepts_ring_colours_of_each_monitor_and_rejects_half_of_them() {
        let all = read_rings("eDP-1@FF0000, 00ff00;HDMI-A-1@#0a0b0c,0000ff,0a0b0c");
        let all = all.expect("one has two and one has three");
        let of = |nth: usize| {
            let Colours { from, middle, end } = all[nth].colours;
            (from, middle, end)
        };
        assert_eq!(of(0), (0xff_0000, None, 0x00_ff00));
        assert_eq!(of(1), (0x0a_0b0c, Some(0x00_00ff), 0x0a_0b0c));
        let told = show_rings(all.iter());
        assert_eq!(told, "eDP-1@ff0000,00ff00; HDMI-A-1@0a0b0c,0000ff,0a0b0c");
        assert_eq!(read_rings(&told), Some(all));
        assert_eq!(read_rings("auto"), Some(Vec::new()));
        let four = "eDP-1@000000,000000,000000,000000";
        for value in [
            "",
            "eDP-1",
            "eDP-1@ff0000",
            "eDP-1@ff0000,red",
            "@0,0",
            four,
        ] {
            assert_eq!(read_rings(value), None, "{value:?}");
        }
        assert_eq!(read_rings("a@000000,000000;a@000000,000000"), None);
    }

    #[test]
    fn accepts_three_accents_of_each_monitor_and_no_other_number() {
        let all = read_accents("eDP-1@FF0000, 00ff00,0000ff;HDMI-A-1@#0a0b0c,0a0b0c,0a0b0c");
        let all = all.expect("both have three");
        assert_eq!(all[0].colours, [0xff_0000, 0x00_ff00, 0x00_00ff]);
        let first = "eDP-1@ff0000,00ff00,0000ff";
        let told = show_accents(&all);
        assert_eq!(told, format!("{first}; HDMI-A-1@0a0b0c,0a0b0c,0a0b0c"));
        assert_eq!(read_accents(&told), Some(all));
        assert_eq!(read_accents("auto"), Some(Vec::new()));
        let four = format!("{first},000000");
        for value in ["", "a@000000,000000", "a@0,0,0", &four] {
            assert_eq!(read_accents(value), None, "{value:?}");
        }
    }

    #[test]
    fn rejects_places_that_are_none_or_of_one_monitor_twice() {
        for value in [
            "",
            "eDP-1",
            "eDP-1@",
            "eDP-1@4",
            "@0,0",
            "eDP-1@0,0;",
            "eDP-1@0,0*0.5",
            "eDP-1@0,0*",
            "eDP-1@99999,0",
            "eDP-1@0,0;eDP-1@1920,0",
        ] {
            assert_eq!(read_places(value), None, "{value:?}");
        }
        let many: Vec<String> = (0..17).map(|n| format!("DP-{n}@0,0")).collect();
        assert_eq!(read_places(&many.join(";")), None);
    }

    #[test]
    fn accepts_workspaces_by_their_names() {
        let all = read_homes("eDP-1@1,2; HDMI-A-1@10").expect("they are declared");
        assert_eq!(all[0].workspaces, [0, 1]);
        assert_eq!(all[1].workspaces, [9]);
        assert_eq!(show_homes(&all), "eDP-1@1,2; HDMI-A-1@10");
        assert_eq!(read_homes("auto"), Some(Vec::new()));
    }

    #[test]
    fn rejects_workspaces_not_declared_or_given_twice() {
        for value in ["", "eDP-1@", "eDP-1@11", "eDP-1@1,1", "a@1;b@1", "a@1;a@2"] {
            assert_eq!(read_homes(value), None, "{value:?}");
        }
    }

    #[test]
    fn accepts_a_primary_by_name_and_none() {
        assert_eq!(read_primary("auto"), Some(None));
        let named = read_primary("eDP-1").expect("a name");
        assert_eq!(show_primary(named.as_deref()), "eDP-1");
        assert_eq!(show_primary(None), "auto");
        assert_eq!(read_primary(" "), None);
    }

    #[test]
    fn a_connector_tells_alike_monitors_apart() {
        let all = ["Make One 24 A".to_owned(), "DP-2".to_owned()];
        let found = |connector| of(&all, |n| n, &on("A", connector));
        assert_eq!(found("DP-1"), Some(&all[0]));
        assert_eq!(found("DP-2"), Some(&all[1]));
        assert_eq!(of(&all, |n| n, &on("B", "DP-3")), None);
    }

    #[test]
    fn rejects_a_monitor_over_another_the_users_own_staying() {
        let rect = |x, w| Rect::new(x, 40, w, 100);
        let x = |all: &[(Rect, bool)]| apart(all).iter().map(|p| p.x).collect::<Vec<_>>();
        // The one nobody placed gives way, whichever came first.
        let all = [(rect(0, 100), false), (rect(50, 100), true)];
        assert_eq!(x(&all), [150, 50]);
        assert_eq!(apart(&all)[0].y, 40);
        // Two on one spot, and one that is in nobody's way.
        let all = [
            (rect(0, 100), true),
            (rect(0, 100), true),
            (rect(200, 100), true),
        ];
        assert_eq!(x(&all), [0, 100, 200]);
    }
}
