//! The clips in rows, the projects and the starred ones first, then day by
//! day. Pure.

use super::view::{size, title, Page, Recorder};
use super::*;
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

const GAP: u32 = 12;
/// What a group is called, above it.
const HEAD: u32 = 30;
/// The time under a clip, and what is between it and the next row.
const FOOT: u32 = 32;
/// In a list: how high a line is, and what is between two.
const LINE: (u32, u32) = (44, 6);

/// The day a clip is of, if its name says, and what it is of.
fn of(clip: &Kept) -> (Option<String>, String) {
    let (name, when) = title(&clip.path);
    let day = when.as_ref().and_then(|w| w.rsplit_once(' ')).map(|(day, _)| day.to_string());
    (day, name)
}

/// Projects, then favourites, then the others.
fn rank(clip: &Kept) -> u8 {
    match (clip.project, clip.starred) {
        (true, _) => 0,
        (_, true) => 1,
        _ => 2,
    }
}

/// How early it comes, its day and what it is of.
type Group = (u8, Option<String>, String);

/// Puts `clips`, newest first, in the order they are shown: projects, those
/// worked on last first, and the starred ones; then each day's, those of one
/// game together.
pub fn arrange(clips: &mut [Kept]) {
    let groups: Vec<Group> = clips.iter().map(|c| (rank(c), of(c).0, of(c).1)).collect();
    let ago = |i: usize| (std::cmp::Reverse(clips[i].saved), clips[i].path.clone());
    let first = |is: &dyn Fn(&Group) -> bool| groups.iter().position(is).unwrap_or(0);
    let mut order: Vec<_> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| match g.0 {
            0 => (0, 0, 0, Some(ago(i)), i),
            1 => (1, 0, 0, None, i),
            _ => (2, first(&|o| o.0 == 2 && o.1 == g.1), first(&|o| o == g), None, i),
        })
        .collect();
    order.sort();
    let sorted: Vec<Kept> = order.iter().map(|o| clips[o.4].clone()).collect();
    clips.clone_from_slice(&sorted);
}

/// Where every clip is, from the top of the first.
pub struct Grid {
    /// The left top corner of each.
    pub at: Vec<(u32, u32)>,
    /// Where each group's name is, how much room it has, and what it says.
    heads: Vec<(Rect, String, String)>,
    /// Of a clip.
    pub w: u32,
    pub h: u32,
    pub all: u32,
    /// How many side by side, and what is under each.
    pub columns: usize,
    foot: u32,
}

impl Grid {
    pub fn new(clips: &[Kept], width: u32, look: Clips) -> Self {
        let columns = match look {
            Clips::Pictures => (width / 205).max(3),
            Clips::Small => (width / 125).max(4),
            Clips::Large => (width / 320).max(2),
            Clips::List => 1,
        };
        let w = (width - (columns - 1) * GAP) / columns;
        let (h, foot) = if look == Clips::List { LINE } else { (w * 5 / 8, FOOT) };
        let columns = columns as usize;
        let mut grid = Grid { at: Vec::new(), heads: Vec::new(), w, h, all: 0, columns, foot };
        let same = |a: &Kept, b: &Kept| rank(a) == rank(b) && (rank(a) < 2 || of(a).0 == of(b).0);
        // Small groups share a row: the columns taken of it.
        let mut taken = 0;
        let across = |k: usize| k as u32 * (w + GAP);
        for group in clips.chunk_by(same) {
            let (day, name) = of(&group[0]);
            let one = group.iter().all(|c| of(c).1 == name);
            let head = match (rank(&group[0]), day) {
                (0, _) => "Projects".to_string(),
                (1, _) => "Favourites".to_string(),
                (_, Some(day)) => day,
                _ if group.iter().all(|c| !c.sound) => "Other videos".into(),
                _ if group.iter().all(|c| c.sound) => "Other sounds".into(),
                _ => "Others".into(),
            };
            let about = if one && rank(&group[0]) == 2 { name } else { String::new() };
            if taken > 0 && taken + group.len() > columns {
                (taken, grid.all) = (0, grid.all + HEAD + h + foot + 6);
            }
            let wide = across(group.len().min(columns)) - GAP;
            grid.heads.push((Rect::new(across(taken), grid.all, wide, 22), head, about));
            for k in 0..group.len() {
                let row = (k / columns) as u32;
                grid.at.push((across(taken + k % columns), grid.all + HEAD + row * (h + foot)));
            }
            taken += group.len();
            if taken >= columns {
                grid.all += HEAD + taken.div_ceil(columns) as u32 * (h + foot) + 6;
                taken = 0;
            }
        }
        if taken > 0 {
            grid.all += HEAD + h + foot + 6;
        }
        grid.all = grid.all.saturating_sub(6);
        grid
    }

    /// How far down it can be scrolled where `view` px of it are seen.
    pub fn most(&self, view: u32) -> f32 {
        self.all.saturating_sub(view) as f32
    }

    pub fn row(&self) -> f32 {
        (self.h + self.foot) as f32
    }

    /// Scrolled from `now` no further than needed to see clip `i` and what is
    /// written about it.
    pub fn showing(&self, i: usize, now: f32, view: u32) -> f32 {
        let Some(&(_, y)) = self.at.get(i) else { return 0.0 };
        let (top, bottom) = (y.saturating_sub(HEAD) as f32, (y + self.h + self.foot) as f32);
        now.min(top).max(bottom - view as f32).clamp(0.0, self.most(view))
    }

    /// The clip a row up or down from `i`, or `i` where there is none.
    pub fn beside(&self, i: usize, down: bool) -> usize {
        let Some(&(x, y)) = self.at.get(i) else { return i };
        let far = |&(k, at): &(usize, &(u32, u32))| (at.1.abs_diff(y), at.0.abs_diff(x), k);
        let there = self.at.iter().enumerate().filter(|(_, at)| if down { at.1 > y } else { at.1 < y });
        there.min_by_key(far).map_or(i, |(k, _)| k)
    }
}

/// `px`, `w` wide and `h` high, less so many rows of the `of` it is shown in
/// at its top and bottom.
fn cropped(px: &Pixels, (w, h): (u32, u32), top: u32, bottom: u32, of: u32) -> (Pixels, u32) {
    let row = |r: u32| (r * h / of.max(1)).min(h);
    let (from, to) = (row(top), (h - row(bottom)).max(row(top) + 1).min(h));
    let part = px.get((from * w) as usize..(to * w) as usize).unwrap_or_default();
    (Arc::new(part.to_vec()), to - from)
}

pub fn draw(page: &mut Page, p: &Panel, rec: Option<&Recorder>, r: Rect) {
    if p.clips.is_empty() {
        let how = match rec {
            Some(rec) if rec.on => format!("Press {} while you play: the last {} seconds are kept.", rec.key, rec.seconds),
            _ => "Turn recording on under the gear, then press its key while you play.".into(),
        };
        page.text(Rect::new(r.x, r.y + r.h / 2 - 40, r.w, 26), "No clips yet", N::fg(), 18.0, HAlign::Center);
        return page.text(Rect::new(r.x, r.y + r.h / 2 - 8, r.w, 20), &how, N::dim(), 13.0, HAlign::Center);
    }
    let grid = Grid::new(&p.clips, r.w, p.look);
    let down = p.pos.value().clamp(0.0, grid.most(r.h)).round() as i64;
    // Where something `h` high at `y` is seen: how much of its top and its
    // bottom is not.
    let seen = |y: u32, h: u32| {
        let top = r.y as i64 + y as i64 - down;
        let over = (r.y as i64 - top).max(0);
        let under = (top + h as i64 - r.bottom() as i64).max(0);
        // A sliver is not worth its shape.
        (over + under + 10 < h as i64).then_some(((top + over) as u32, over as u32, under as u32))
    };
    for (at, head, about) in &grid.heads {
        if let Some((y, 0, 0)) = seen(at.y, 22) {
            let (x, w) = (r.x + at.x, page.fonts.measure(Family::Sans, head, 14.0, 0.0) + 12);
            page.text(Rect::new(x, y, w + 8, 22), head, N::fg(), 14.0, HAlign::Left);
            page.text(Rect::new(x + w, y, at.w.saturating_sub(w), 22), about, N::dim(), 13.0, HAlign::Left);
        }
    }
    for (i, &(x, y)) in grid.at.iter().enumerate() {
        if p.look == Clips::List {
            if let Some((top, over, under)) = seen(y, grid.h) {
                line(page, p, i, Rect::new(r.x, top, grid.w, grid.h - over - under), (over, under), grid.h);
            }
            continue;
        }
        if let Some((top, over, under)) = seen(y, grid.h) {
            let whole = Rect::new(r.x + x, top, grid.w, grid.h - over - under);
            card(page, p, i, whole, (over, under), grid.h);
        }
        if let Some((y, 0, 0)) = seen(y + grid.h + 6, 18) {
            let (name, when) = title(&p.clips[i].path);
            let time = when.as_deref().and_then(|w| w.rsplit_once(' ')).map(|(_, time)| time.to_string());
            let color = if chosen(p, i) { N::fg() } else { N::dim() };
            let w = if time.is_some() { grid.w - 48 } else { grid.w };
            page.text(Rect::new(r.x + x + 2, y, w, 18), &name, color, 12.0, HAlign::Left);
            page.text(Rect::new(r.x + x + grid.w - 46, y, 44, 18), &time.unwrap_or_default(), N::dim(), 12.0, HAlign::Right);
        }
    }
    if grid.most(r.h) > 0.0 {
        // How far down that is.
        let h = (r.h as f32 * r.h as f32 / grid.all as f32).max(28.0);
        let y = r.y as f32 + (r.h as f32 - h) * down as f32 / grid.most(r.h);
        page.panel(Rect::new(r.right() + 8, y as u32, 4, h as u32), N::track(), 2.0);
    }
}

/// The still of what has one.
fn pictured(found: &(Source, Look)) -> Option<(&Pixels, (u32, u32))> {
    if let Look::Still(px) = &found.1 { Some((px, STILL)) } else { None }
}

/// Whether the keys are at the clip `i`.
fn chosen(p: &Panel, i: usize) -> bool {
    i == p.adding.as_ref().map_or(p.sel, |a| a.at)
}

/// How long it is as it is made now.
fn lasts(p: &Panel, clip: &Kept) -> Option<String> {
    let long = |e: &Edit| e.length();
    let s = p.works.edits.get(&clip.path).map(long).or(p.found.get(&clip.path)?.as_ref().map(|f| f.0.length))?.round() as u64;
    Some(format!("{}:{:02}", s / 60, s % 60))
}

/// What there is to say of it beside its name: of a project how many clips it
/// has, of a clip that something was done to it.
fn about(p: &Panel, clip: &Kept) -> Option<String> {
    match (clip.project, p.works.clips(&clip.path)) {
        (true, 1) => Some("1 clip".into()),
        (true, n) => Some(format!("{n} clips")),
        _ => p.works.edits.contains_key(&clip.path).then(|| "Edited".into()),
    }
}

/// Which of those to be added it is, on its picture at `r`.
fn added(page: &mut Page, p: &Panel, path: &Path, r: Rect) {
    if let Some(k) = p.adding.as_ref().and_then(|a| a.number(path)) {
        joining::number(page, (r.x + 8, r.y + 8), k);
    }
}

/// The clip `i` as a line of the list, of which `r` is seen: all but `cut` px
/// at its top and bottom.
fn line(page: &mut Page, p: &Panel, i: usize, r: Rect, cut: (u32, u32), full: u32) {
    let clip = &p.clips[i];
    let act = Act::Card(i as u16);
    let (chosen, over) = (chosen(p, i), page.over(act));
    let fill = if chosen { N::accent() } else if over { N::press_tint() } else { N::hover_tint() };
    page.panel(r, fill, 10.0);
    let found = p.found.get(&clip.path).and_then(|f| f.as_ref());
    let playing = p.glance.as_ref().filter(|g| g.clip == i).and_then(|g| g.frame.as_ref().map(|f| (f, g.size)));
    let still = Rect::new(r.x + 4, r.y + if cut.0 == 0 { 4 } else { 0 }, (full - 8) * 8 / 5, 0);
    let still = Rect { h: (r.bottom() - if cut.1 == 0 { 4 } else { 0 }).saturating_sub(still.y), ..still };
    if let Some(Look::Wave(all)) = found.map(|f| &f.1) {
        page.panel(still, N::solid(N::bg()), 7.0);
        wave::small(page, all, Rect::new(still.x + 4, still.y, still.w - 8, still.h), 1.0);
    } else if let Some((px, (sw, sh))) = playing.or(found.and_then(pictured)) {
        let whole = cut == (0, 0);
        let (px, sh) = if whole { (px.clone(), sh) } else { cropped(px, (sw, sh), cut.0.saturating_sub(4), cut.1.saturating_sub(4), full - 8) };
        page.items.push(Item::Cover { rect: still, radius: 7.0, sw, sh, px, dim: 0.0, there: 1.0, fade: None });
    }
    if r.h >= 36 {
        added(page, p, &clip.path, r);
    }
    if r.h >= 24 {
        let (name, when) = title(&clip.path);
        let (ink, quiet) = if chosen { (N::on_accent(), N::on_accent()) } else { (N::fg(), N::dim()) };
        let length = lasts(p, clip).unwrap_or_default();
        let large = if clip.project { String::new() } else { size(clip.bytes) };
        // From the right: how large, how long, when and what was done; the
        // name has the rest.
        let mut x = r.right() - 14;
        for (text, w) in [(large, 62), (length, 44), (when.unwrap_or_default(), 92), (about(p, clip).unwrap_or_default(), 60)] {
            x -= w;
            page.text(Rect::new(x, r.y, w, r.h), &text, quiet, 12.0, HAlign::Right);
        }
        let mut left = still.right() + 12;
        if clip.starred {
            page.items.push(Item::Icon { rect: Rect::new(left, r.y + (r.h - 14) / 2, 14, 14), icon: Icon::Star, color: if chosen || !N::accents::several() { ink } else { N::mark() } });
            left += 22;
        }
        page.text(Rect::new(left, r.y, x.saturating_sub(left + 10), r.h), &name, ink, 13.0, HAlign::Left);
    }
    page.hit(r, r, act);
}

/// The clip `i`, of which `r` is seen: all but `cut` px at its top and bottom.
fn card(page: &mut Page, p: &Panel, i: usize, r: Rect, cut: (u32, u32), full: u32) {
    let clip = &p.clips[i];
    let act = Act::Card(i as u16);
    let whole = cut == (0, 0);
    if chosen(p, i) {
        let up = if cut.0 == 0 { 3 } else { 0 };
        let down = if cut.1 == 0 { 3 } else { 0 };
        page.panel(Rect::new(r.x - 3, r.y - up, r.w + 6, r.h + up + down), N::accent(), 13.0);
    }
    let found = p.found.get(&clip.path).and_then(|f| f.as_ref());
    let playing = p.glance.as_ref().filter(|g| g.clip == i).and_then(|g| g.frame.as_ref().map(|f| (f, g.size)));
    match playing.or(found.and_then(pictured)) {
        _ if found.is_some_and(|f| f.0.is_sound()) => {
            if let Some(Look::Wave(all)) = found.map(|f| &f.1) {
                wave::card(page, all, r, full);
            }
        }
        Some((px, (sw, sh))) => {
            let (px, sh) = if whole { (px.clone(), sh) } else { cropped(px, (sw, sh), cut.0, cut.1, full) };
            page.items.push(Item::Cover { rect: r, radius: 10.0, sw, sh, px, dim: 0.0, there: 1.0, fade: None });
        }
        None => {
            // Not see-through to the rim behind it.
            page.panel(r, N::solid(N::bg()), 10.0);
            page.panel(r, N::hover_tint(), 10.0);
        }
    }
    if whole {
        added(page, p, &clip.path, r);
        let white = [255, 255, 255, 235];
        if clip.starred {
            page.items.push(Item::Icon { rect: Rect::new(r.right() - 24, r.y + 9, 15, 15), icon: Icon::Star, color: white });
        }
        if let Some(length) = lasts(p, clip) {
            let at = Rect::new(r.right() - 46, r.bottom() - 26, 38, 18);
            page.panel(at, [0, 0, 0, 150], 6.0);
            page.text(at, &length, white, 11.0, HAlign::Center);
        }
        let large = (page.over(act) && !clip.project).then(|| size(clip.bytes));
        if let Some(text) = large.or_else(|| about(p, clip)) {
            let at = Rect::new(r.x + 8, r.bottom() - 26, 58, 18);
            page.panel(at, [0, 0, 0, 150], 6.0);
            page.text(at, &text, white, 11.0, HAlign::Center);
        }
    }
    page.hit(r, r, act);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(name: &str, starred: bool) -> Kept {
        Kept { path: format!("/c/{name}.mp4").into(), bytes: 1, starred, ..Kept::default() }
    }

    fn some() -> Vec<Kept> {
        let mut clips = vec![
            clip("Overwatch 2026-12-24 12-00-00", false),
            clip("Portal 2026-12-24 11-00-00", false),
            clip("Overwatch 2026-12-24 10-00-00", false),
            clip("Overwatch 2026-12-23 10-00-00", true),
            clip("holiday", false),
            clip("Portal 2026-12-23 09-00-00", false),
        ];
        arrange(&mut clips);
        clips
    }

    #[test]
    fn favourites_come_first_then_each_day_with_a_game_s_together() {
        let names: Vec<_> = some().iter().map(|c| title(&c.path)).map(|(n, w)| format!("{n} {}", w.unwrap_or_default())).collect();
        assert_eq!(names, ["Overwatch 23 Dec 10:00", "Overwatch 24 Dec 12:00", "Overwatch 24 Dec 10:00", "Portal 24 Dec 11:00", "holiday ", "Portal 23 Dec 09:00"]);
        let grid = Grid::new(&some(), 648, Clips::Pictures);
        let heads: Vec<_> = grid.heads.iter().map(|h| (h.1.as_str(), h.2.as_str())).collect();
        assert_eq!(heads, [("Favourites", ""), ("24 Dec", ""), ("Other videos", "holiday"), ("23 Dec", "Portal")]);
    }

    #[test]
    fn up_and_down_go_to_the_nearest_in_the_next_row_and_stop_at_the_ends() {
        let grid = Grid::new(&some(), 648, Clips::Pictures);
        // One favourite, three of a day, and two groups of one in a row.
        assert_eq!([0, 1, 2, 3, 5].map(|i| grid.beside(i, true)), [1, 4, 5, 5, 5]);
        assert_eq!([0, 3, 4, 5].map(|i| grid.beside(i, false)), [0, 0, 1, 2]);
    }

    #[test]
    fn days_of_few_clips_share_a_row_and_no_two_clips_a_place() {
        for days in [vec![1, 1, 1, 1], vec![2, 1, 2, 2], vec![1, 3, 1, 7, 1, 1], vec![4, 2]] {
            let of_day = |(d, n): (usize, &usize)| (0..*n).map(move |k| clip(&format!("A 2026-12-{:02} 12-00-{k:02}", 28 - d), false)).collect::<Vec<_>>();
            let clips: Vec<Kept> = days.iter().enumerate().flat_map(of_day).collect();
            let grid = Grid::new(&clips, 648, Clips::Pictures);
            let mut order = grid.at.iter().map(|&(x, y)| (y, x)).collect::<Vec<_>>();
            order.dedup();
            assert!(order.len() == clips.len() && order.is_sorted(), "{days:?}: {order:?}");
            assert!(grid.at.iter().all(|&(x, y)| x + grid.w <= 648 && y + grid.h <= grid.all), "{days:?}");
            assert_eq!(grid.heads.len(), days.len());
        }
        assert_eq!(Grid::new(&some()[4..], 648, Clips::Pictures).at.iter().map(|a| a.1).collect::<Vec<_>>(), [HEAD, HEAD]);
    }

    #[test]
    fn however_they_are_shown_they_fit_and_a_page_is_some_rows() {
        let clips: Vec<Kept> = (0..60).map(|i| clip(&format!("A 2026-12-24 12-00-{i:02}"), i < 4)).collect();
        for width in [504, 648, 1400] {
            let columns = [Clips::Small, Clips::Pictures, Clips::Large, Clips::List].map(|look| {
                let grid = Grid::new(&clips, width, look);
                assert!(grid.at.iter().all(|&(x, y)| x + grid.w <= width && y + grid.h <= grid.all), "{width} {look:?}");
                assert!(grid.at.windows(2).all(|p| p[0].1 < p[1].1 || p[0].0 + grid.w < p[1].0), "{width} {look:?}");
                grid.columns
            });
            assert!(columns.windows(2).all(|c| c[0] > c[1]), "{width}: {columns:?}");
        }
    }

    #[test]
    fn it_scrolls_no_further_than_needed_and_never_past_its_end() {
        let clips: Vec<Kept> = (0..60).map(|i| clip(&format!("A 2026-12-24 12-00-{i:02}"), false)).collect();
        let grid = Grid::new(&clips, 648, Clips::Pictures);
        assert_eq!(grid.showing(4, 0.0, 600), 0.0);
        let down = grid.showing(30, 0.0, 600);
        assert!(down > 0.0 && grid.showing(30, down, 600) == down);
        assert_eq!(grid.showing(59, 0.0, 600), grid.showing(59, 1e6, 600));
        assert!(grid.showing(59, 1e6, 600) <= grid.most(600));
        assert_eq!(grid.showing(0, down, 600), 0.0);
    }

    #[test]
    fn a_picture_cut_at_the_top_shows_its_lower_rows() {
        let px: Pixels = Arc::new((0..40).map(|i| i / 4).collect());
        let (part, h) = cropped(&px, (4, 10), 10, 5, 50);
        assert_eq!((h, part[0], part[part.len() - 1]), (7, 2, 8));
    }
}
