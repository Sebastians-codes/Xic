//! The page of the launcher, the wallpaper picker and xlip: where each opens,
//! how it shows what is in it, and how a new wallpaper comes to the screen
//! ([`super::super::stand::Panels`]). Which folder they come from is
//! [`super::walls`].

use super::tiles::{Piece, Picture};
use super::*;
use crate::app::stand::{Apps, Clips, Place, Walls, Which, ROWS};
use crate::config::Look;
use crate::services::arrival::{Arrival, Field};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) const PAGE: PageMod = PageMod { layout, press, key: walls::key, drag: super::no_drag, capture: super::no_capture };

/// The places' pictures, in the order of [`Place::ALL`].
const PLACES: [(&str, &[Piece]); Place::ALL.len()] = [
    ("Bottom", &[(28.0, 20.0, 44.0, 30.0, 4.0)]),
    ("Top", &[(28.0, 0.0, 44.0, 30.0, 4.0)]),
    ("Middle", &[(26.0, 10.0, 48.0, 30.0, 4.0)]),
    ("Left", &[(0.0, 6.0, 28.0, 38.0, 4.0)]),
    ("Right", &[(72.0, 6.0, 28.0, 38.0, 4.0)]),
    ("Whole screen", &[(0.0, 0.0, 100.0, 50.0, 6.0)]),
];

/// The picker's looks, in the order of [`Walls::ALL`].
fn picture(look: Walls) -> &'static [Piece] {
    match look {
        Walls::Tunnel => &[(3.0, 4.0, 15.0, 11.0, 2.0), (80.0, 5.0, 17.0, 12.0, 2.0), (6.0, 33.0, 17.0, 12.0, 2.0), (78.0, 34.0, 15.0, 11.0, 2.0), (22.0, 12.0, 9.0, 6.0, 1.0), (69.0, 13.0, 9.0, 6.0, 1.0), (23.0, 27.0, 8.0, 5.0, 1.0), (69.0, 27.0, 8.0, 5.0, 1.0), (34.0, 14.0, 32.0, 21.0, 3.0)],
        Walls::Galaxy => &[(62.0, 6.0, 9.0, 6.0, 1.0), (75.0, 9.0, 11.0, 7.0, 1.0), (85.0, 19.0, 11.0, 7.0, 1.0), (78.0, 30.0, 12.0, 8.0, 1.0), (64.0, 38.0, 13.0, 8.0, 1.0), (24.0, 38.0, 13.0, 8.0, 1.0), (10.0, 30.0, 12.0, 8.0, 1.0), (4.0, 19.0, 11.0, 7.0, 1.0), (14.0, 9.0, 11.0, 7.0, 1.0), (29.0, 6.0, 9.0, 6.0, 1.0), (36.0, 15.0, 28.0, 19.0, 3.0)],
        Walls::Globe => &[(39.0, 2.0, 10.0, 5.0, 2.0), (51.0, 2.0, 10.0, 5.0, 2.0), (29.0, 9.0, 11.0, 7.0, 2.0), (60.0, 9.0, 11.0, 7.0, 2.0), (25.0, 19.0, 8.0, 12.0, 2.0), (67.0, 19.0, 8.0, 12.0, 2.0), (29.0, 34.0, 11.0, 7.0, 2.0), (60.0, 34.0, 11.0, 7.0, 2.0), (39.0, 43.0, 10.0, 5.0, 2.0), (51.0, 43.0, 10.0, 5.0, 2.0), (35.0, 16.0, 30.0, 18.0, 3.0)],
        Walls::Wall => &[(3.0, 3.0, 17.0, 14.0, 2.0), (22.0, 5.0, 15.0, 12.0, 2.0), (63.0, 5.0, 15.0, 12.0, 2.0), (80.0, 3.0, 17.0, 14.0, 2.0), (3.0, 19.0, 17.0, 13.0, 2.0), (80.0, 19.0, 17.0, 13.0, 2.0), (3.0, 34.0, 17.0, 14.0, 2.0), (22.0, 34.0, 15.0, 12.0, 2.0), (63.0, 34.0, 15.0, 12.0, 2.0), (80.0, 34.0, 17.0, 14.0, 2.0), (39.0, 5.0, 22.0, 7.0, 2.0), (39.0, 39.0, 22.0, 7.0, 2.0), (22.0, 19.0, 14.0, 13.0, 2.0), (64.0, 19.0, 14.0, 13.0, 2.0), (38.0, 14.0, 24.0, 23.0, 3.0)],
        Walls::Spiral => &[(60.0, 3.0, 13.0, 8.0, 2.0), (43.0, 7.0, 10.0, 5.0, 1.0), (22.0, 9.0, 13.0, 8.0, 2.0), (34.0, 15.0, 32.0, 20.0, 3.0), (66.0, 33.0, 13.0, 8.0, 2.0), (47.0, 38.0, 10.0, 5.0, 1.0), (28.0, 39.0, 13.0, 8.0, 2.0)],
        Walls::Billboard => &[(24.0, 3.0, 9.0, 32.0, 1.0), (34.5, 3.0, 9.0, 32.0, 1.0), (45.0, 3.0, 9.0, 32.0, 1.0), (55.5, 3.0, 9.0, 32.0, 1.0), (66.0, 3.0, 9.0, 32.0, 1.0), (12.0, 39.0, 13.0, 8.0, 1.0), (27.0, 39.0, 13.0, 8.0, 1.0), (42.0, 38.0, 16.0, 10.0, 2.0), (60.0, 39.0, 13.0, 8.0, 1.0), (75.0, 39.0, 13.0, 8.0, 1.0)],
        Walls::Slices => &[(4.0, 10.0, 7.0, 30.0, 3.0), (13.0, 10.0, 7.0, 30.0, 3.0), (22.0, 10.0, 7.0, 30.0, 3.0), (31.0, 8.0, 38.0, 34.0, 4.0), (71.0, 10.0, 7.0, 30.0, 3.0), (80.0, 10.0, 7.0, 30.0, 3.0), (89.0, 10.0, 7.0, 30.0, 3.0)],
        Walls::Flow => &[(4.0, 15.0, 8.0, 20.0, 2.0), (14.0, 13.0, 9.0, 24.0, 2.0), (25.0, 11.0, 10.0, 28.0, 2.0), (37.0, 7.0, 26.0, 36.0, 3.0), (65.0, 11.0, 10.0, 28.0, 2.0), (77.0, 13.0, 9.0, 24.0, 2.0), (88.0, 15.0, 8.0, 20.0, 2.0)],
        Walls::Ring => &[(30.0, 5.0, 16.0, 8.0, 2.0), (54.0, 5.0, 16.0, 8.0, 2.0), (8.0, 13.0, 20.0, 12.0, 2.0), (72.0, 13.0, 20.0, 12.0, 2.0), (31.0, 22.0, 38.0, 22.0, 4.0)],
        Walls::Fan => &[(6.0, 24.0, 12.0, 20.0, 3.0), (20.0, 16.0, 12.0, 24.0, 3.0), (34.0, 8.0, 32.0, 30.0, 4.0), (68.0, 16.0, 12.0, 24.0, 3.0), (82.0, 24.0, 12.0, 20.0, 3.0)],
        Walls::Deck => &[(8.0, 10.0, 22.0, 28.0, 4.0), (34.0, 5.0, 42.0, 3.0, 1.0), (36.0, 10.0, 42.0, 3.0, 1.0), (38.0, 15.0, 44.0, 28.0, 4.0)],
        Walls::Bubbles => &[(5.0, 18.0, 11.0, 14.0, 6.0), (19.0, 14.0, 17.0, 22.0, 9.0), (38.0, 9.0, 25.0, 32.0, 14.0), (65.0, 14.0, 17.0, 22.0, 9.0), (85.0, 18.0, 11.0, 14.0, 6.0)],
        Walls::Film => &[(3.0, 18.0, 17.0, 14.0, 2.0), (22.0, 18.0, 17.0, 14.0, 2.0), (41.0, 16.0, 19.0, 18.0, 2.0), (62.0, 18.0, 17.0, 14.0, 2.0), (81.0, 18.0, 16.0, 14.0, 2.0)],
        Walls::Grid => &[(8.0, 6.0, 26.0, 17.0, 3.0), (37.0, 6.0, 26.0, 17.0, 3.0), (66.0, 6.0, 26.0, 17.0, 3.0), (8.0, 27.0, 26.0, 17.0, 3.0), (37.0, 27.0, 26.0, 17.0, 3.0), (66.0, 27.0, 26.0, 17.0, 3.0)],
    }
}

fn layout(c: &mut Ctx, v: &View, _m: &Mon) {
    let p = &v.panels;
    let one_of = |all: usize, name: &dyn Fn(usize) -> &'static str| (0..all).map(name).collect::<Vec<_>>();

    c.group("Launcher");
    stands(c, v, Which::Launcher, "Where it opens");
    c.choose("The apps are", "until you type something", &one_of(Apps::ALL.len(), &|k| Apps::ALL[k].name()), Apps::ALL.iter().position(|a| *a == p.apps), &|k| Act::AppsLook(k as u8));
    c.also("launcher icons tiles list style");
    let rows = ROWS.map(|n| n.to_string());
    c.choose("Rows at most", "", &rows.each_ref().map(String::as_str), ROWS.iter().position(|r| *r == p.rows), &|k| Act::AppsRows(k as u8));
    c.also("launcher height results");
    c.toggle("Power buttons", "lock, log out, restart and shut down, at the bottom left", p.power, Act::AppsPower);
    c.also("launcher session logout reboot poweroff icons");

    c.group("Wallpapers");
    walls::rows(c, v);

    c.group("Wallpaper picker");
    stands(c, v, Which::Picker, "Where the picker opens");
    c.label(c.y, "The wallpapers are", "each moves in its own way");
    c.also("picker style look animation cover flow ring fan deck bubbles film grid slices tunnel galaxy globe video wall spiral billboard");
    c.y += ROW_I;
    let looks: Vec<_> = Walls::ALL.iter().map(|w| (w.name(), Picture::Pieces(picture(*w)))).collect();
    c.tiles(4, &looks, Walls::ALL.iter().position(|w| *w == p.walls).unwrap_or(0), &Act::WallsLook);
    c.label(c.y, "How a new one comes to the screen", "hold the pointer over one to see it");
    c.also("wallpaper transition animation ripple burn fade shatter black hole water cube page doors flip warp melt glitch");
    c.y += ROW_I;
    arrivals(c, v);

    c.group("xlip");
    stands(c, v, Which::Xlip, "Where xlip opens");
    c.choose("The clips are", "", &one_of(Clips::ALL.len(), &|k| Clips::ALL[k].name()), Clips::ALL.iter().position(|a| *a == p.clips), &|k| Act::ClipsLook(k as u8));
    c.also("xlip style look");
    c.toggle("The clips on the right", "and the player on the left", p.mirrored, Act::Mirrored);
    c.also("xlip mirrored side swap");

    c.group("xsboard");
    stands(c, v, Which::Xsboard, "Where the soundboard opens");
    c.also("xsboard soundboard sounds");
}

/// Where one of them opens.
fn stands(c: &mut Ctx, v: &View, which: Which, name: &str) {
    let spot = v.panels.spot(which);
    let k = which as u8;
    c.push(name, "", ("Open it", 90), Act::PanelTry(k));
    c.also("place position side edge middle full screen");
    let places = PLACES.map(|(name, pieces)| (name, Picture::Pieces(pieces)));
    let on = Place::ALL.iter().position(|p| *p == spot.place).unwrap_or(0);
    c.tiles(PLACES.len(), &places, on, &|at| Act::PanelPlace(k, at));
    let can = spot.place.edge().is_some();
    c.toggle_if("Float off the edge", if can { "a little away from it, all corners round" } else { "only at an edge of the screen" }, spot.off && can, Act::PanelOff(k), can);
}

/// The ways a wallpaper can come, each caught half way; the one under the
/// pointer comes as it would on the screen.
fn arrivals(c: &mut Ctx, v: &View) {
    let shots: Vec<_> = Arrival::ALL
        .iter()
        .enumerate()
        .map(|(k, way)| {
            let key = KEY_ARRIVES | k as u32;
            let seen = c.hover == Some(Act::Arrives(k as u8).target());
            let t = if seen { c.anim.run(key, 1.4) } else { c.anim.forget(key, 0.5) };
            (way.name(), Picture::Shot(shot(k, t), SHOT))
        })
        .collect();
    let on = Arrival::ALL.iter().position(|a| *a == v.panels.arrival).unwrap_or(0);
    c.tiles(4, &shots, on, &Act::Arrives);
}

const SHOT: (u32, u32) = tiles::size(4);
/// So many pictures of one coming are kept.
const FRAMES: f32 = 48.0;

type Shot = Arc<Vec<u32>>;

#[derive(Default)]
struct Shots {
    ways: Vec<Field>,
    /// The two pictures one turns into the other, and the colours they are of.
    ends: Option<([[u8; 4]; 2], Shot, Shot)>,
    drawn: HashMap<(usize, u8), Arc<Vec<u32>>>,
}

/// Way `k` when so much of its time is over.
fn shot(k: usize, t: f32) -> Arc<Vec<u32>> {
    thread_local!(static SHOTS: RefCell<Shots> = RefCell::default());
    let (w, h) = SHOT;
    SHOTS.with_borrow_mut(|s| {
        if s.ways.is_empty() {
            s.ways = Arrival::ALL.iter().map(|a| Field::new(*a, SHOT, (0.5, 0.6), 7)).collect();
        }
        let (accent, other) = (N::accent(), N::level());
        if s.ends.as_ref().is_none_or(|(of, ..)| *of != [accent, other]) {
            // Dusk over hills, in the one if there are two, and the accent's day.
            let sky = |top: [u8; 4], foot: [u8; 4]| {
                let at = |i: u32| {
                    let (x, y) = ((i % w) as f32 / w as f32, (i / w) as f32 / h as f32);
                    let hill = y > 0.72 + 0.12 * (x * 7.0).sin();
                    let c = mix(top, foot, if hill { 0.15 } else { y });
                    u32::from_be_bytes([255, c[0], c[1], c[2]])
                };
                Arc::new((0..w * h).map(at).collect::<Vec<u32>>())
            };
            let (dark, white) = ([18, 20, 30, 255], [255, 255, 255, 255]);
            let dusk = if N::accents::several() { mix(dark, other, 0.55) } else { mix(dark, white, 0.35) };
            s.ends = Some(([accent, other], sky(dark, dusk), sky(mix(accent, dark, 0.35), mix(accent, white, 0.55))));
            s.drawn.clear();
        }
        let Shots { ways, ends: Some((_, old, new)), drawn } = s else { return Arc::default() };
        let frame = (t.clamp(0.0, 1.0) * FRAMES).round();
        let picture = drawn.entry((k, frame as u8)).or_insert_with(|| {
            let drawn = |k: usize| {
                let mut out = vec![0; (w * h) as usize];
                ways[k].draw(frame / FRAMES, 0..h, (old, new), &mut out, accent);
                out
            };
            Arc::new(if Arrival::ALL[k] == Arrival::Surprise { some_of_each([1, 2, 5, 13].map(drawn)) } else { drawn(k) })
        });
        picture.clone()
    })
}

/// One picture of a strip of each, for the way that can be any of them.
fn some_of_each<const N: usize>(all: [Vec<u32>; N]) -> Vec<u32> {
    let strip = SHOT.0 as usize / N;
    (0..all[0].len()).map(|i| i % SHOT.0 as usize).enumerate().map(|(i, x)| if x % strip == 0 && x > 0 { 0xFF00_0000 } else { all[(x / strip).min(N - 1)][i] }).collect()
}

fn press(app: &mut AppState, act: Act, _i: usize, _name: &str) -> bool {
    let spot = |app: &mut AppState, which: u8, how: &dyn Fn(&mut crate::app::stand::Spot)| {
        if let Some(s) = app.panels.spots.get_mut(which as usize) {
            how(s);
        }
    };
    fn of<T: Copy>(all: &[T], k: u8, now: &mut T) {
        *now = all.get(k as usize).copied().unwrap_or(*now);
    }
    match act {
        Act::PanelPlace(which, k) => spot(app, which, &|s| of(&Place::ALL, k, &mut s.place)),
        Act::PanelOff(which) => spot(app, which, &|s| s.off = !s.off),
        Act::AppsLook(k) => of(Apps::ALL, k, &mut app.panels.apps),
        Act::AppsRows(k) => of(&ROWS, k, &mut app.panels.rows),
        Act::AppsPower => app.panels.power = !app.panels.power,
        Act::WallsLook(k) => of(Walls::ALL, k, &mut app.panels.walls),
        Act::Arrives(k) => of(Arrival::ALL, k, &mut app.panels.arrival),
        Act::ClipsLook(k) => of(Clips::ALL, k, &mut app.panels.clips),
        Act::Mirrored => app.panels.mirrored = !app.panels.mirrored,
        Act::PanelTry(which) => {
            let here = app.settings.unwrap_or(0);
            app.toggle_settings();
            match Which::ALL.get(which as usize) {
                Some(Which::Launcher) => app.launcher_cmd(Some(crate::launcher::Mode::Apps), false),
                Some(Which::Picker) => app.toggle_carousel(here),
                Some(Which::Xlip) => app.toggle_xlip(here),
                Some(Which::Xsboard) => app.toggle_xsboard(here),
                None => {}
            }
            return true;
        }
        act => return walls::press(app, act),
    }
    app.panels.save();
    true
}

#[cfg(test)]
mod tests {
    use super::super::tests::{one_monitor, view};
    use super::*;

    #[test]
    fn what_is_chosen_is_what_the_panels_go_by() {
        let mut app = one_monitor();
        app.settings = Some(0);
        app.settings_page = PAGE_PANELS;
        for act in [Act::PanelPlace(1, 3), Act::PanelOff(1), Act::AppsLook(2), Act::AppsRows(3), Act::AppsPower, Act::WallsLook(7), Act::Arrives(19), Act::ClipsLook(3), Act::Mirrored] {
            app.settings_press(act.target());
        }
        let p = app.panels;
        assert_eq!((p.place(Which::Picker), p.spot(Which::Picker).off), (Place::Left, true));
        assert_eq!((p.apps, p.rows, p.power, p.walls, p.arrival, p.clips, p.mirrored), (Apps::Tiles, 12, true, Walls::Flow, Arrival::Burn, Clips::List, true));
        app.settings_press(Act::WallsLook(200).target());
        assert_eq!(app.panels, p, "there is no such look");
    }

    #[test]
    fn the_way_under_the_pointer_comes_and_the_others_wait_half_way() {
        let v = View { page: PAGE_PANELS, ..view(1) };
        let (fonts, mut anim) = (super::super::tests::fonts(), SetAnim::default());
        let shots = |hover: Option<Target>, anim: &SetAnim| -> Vec<Arc<Vec<u32>>> {
            let items = shell::page(&v, PAGE_PANELS, hover, (&fonts, anim), 700).items;
            items.into_iter().filter_map(|it| if let Item::Cover { px, .. } = it { Some(px) } else { None }).collect()
        };
        let still = shots(None, &anim);
        assert!(!still.is_empty());
        let over = Some(Act::Arrives(1).target());
        let first = shots(over, &anim);
        assert_ne!(first[1], still[1]);
        assert_eq!(first[2..], still[2..]);
        assert!((0..10).all(|_| anim.step(0.05)));
        assert_ne!(shots(over, &anim)[1], first[1], "it goes on");
        assert_eq!(shots(None, &anim), still, "left alone it is as before");
    }
}
