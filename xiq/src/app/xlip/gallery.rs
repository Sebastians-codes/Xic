//! The clips in rows, the starred ones first, then day by day. Pure.

use super::view::{size, title, Page, Recorder};
use super::*;
use crate::ui::render::path::Icon;
use crate::ui::scene::{HAlign, Item};

/// How many side by side.
pub const COLUMNS: usize = 3;
const GAP: u32 = 12;
/// What a group is called, above it.
const HEAD: u32 = 30;
/// The time under a clip, and what is between it and the next row.
const FOOT: u32 = 32;

/// The day a clip is of, if its name says, and what it is of.
fn of(clip: &Kept) -> (Option<String>, String) {
    let (name, when) = title(&clip.path);
    let day = when.as_ref().and_then(|w| w.rsplit_once(' ')).map(|(day, _)| day.to_string());
    (day, name)
}

/// Whether it is starred, its day and what it is of.
type Group = (bool, Option<String>, String);

/// Puts `clips`, newest first, in the order they are shown: the starred ones,
/// then each day's, those of one game together.
pub fn arrange(clips: &mut [Kept]) {
    let groups: Vec<Group> = clips.iter().map(|c| (c.starred, of(c).0, of(c).1)).collect();
    let first = |is: &dyn Fn(&Group) -> bool| groups.iter().position(is).unwrap_or(0);
    let mut order: Vec<_> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| match g.0 {
            true => (0, 0, 0, i),
            false => (1, first(&|o| !o.0 && o.1 == g.1), first(&|o| o == g), i),
        })
        .collect();
    order.sort();
    let sorted: Vec<Kept> = order.iter().map(|o| clips[o.3].clone()).collect();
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
}

impl Grid {
    pub fn new(clips: &[Kept], width: u32) -> Self {
        let w = (width - (COLUMNS as u32 - 1) * GAP) / COLUMNS as u32;
        let h = w * 5 / 8;
        let mut grid = Grid { at: Vec::new(), heads: Vec::new(), w, h, all: 0 };
        let same = |a: &Kept, b: &Kept| a.starred == b.starred && (a.starred || of(a).0 == of(b).0);
        // Small groups share a row: the columns taken of it.
        let mut taken = 0;
        let across = |k: usize| k as u32 * (w + GAP);
        for group in clips.chunk_by(same) {
            let (day, name) = of(&group[0]);
            let one = group.iter().all(|c| of(c).1 == name);
            let head = match (group[0].starred, day) {
                (true, _) => "Favourites".to_string(),
                (_, Some(day)) => day,
                _ => "Other videos".into(),
            };
            let about = if one && !group[0].starred { name } else { String::new() };
            if taken > 0 && taken + group.len() > COLUMNS {
                (taken, grid.all) = (0, grid.all + HEAD + h + FOOT + 6);
            }
            let wide = across(group.len().min(COLUMNS)) - GAP;
            grid.heads.push((Rect::new(across(taken), grid.all, wide, 22), head, about));
            for k in 0..group.len() {
                let row = (k / COLUMNS) as u32;
                grid.at.push((across(taken + k % COLUMNS), grid.all + HEAD + row * (h + FOOT)));
            }
            taken += group.len();
            if taken >= COLUMNS {
                grid.all += HEAD + taken.div_ceil(COLUMNS) as u32 * (h + FOOT) + 6;
                taken = 0;
            }
        }
        if taken > 0 {
            grid.all += HEAD + h + FOOT + 6;
        }
        grid.all = grid.all.saturating_sub(6);
        grid
    }

    /// How far down it can be scrolled where `view` px of it are seen.
    pub fn most(&self, view: u32) -> f32 {
        self.all.saturating_sub(view) as f32
    }

    pub fn row(&self) -> f32 {
        (self.h + FOOT) as f32
    }

    /// Scrolled from `now` no further than needed to see clip `i` and what is
    /// written about it.
    pub fn showing(&self, i: usize, now: f32, view: u32) -> f32 {
        let Some(&(_, y)) = self.at.get(i) else { return 0.0 };
        let (top, bottom) = (y.saturating_sub(HEAD) as f32, (y + self.h + FOOT) as f32);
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
    let grid = Grid::new(&p.clips, r.w);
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
        if let Some((top, over, under)) = seen(y, grid.h) {
            let whole = Rect::new(r.x + x, top, grid.w, grid.h - over - under);
            card(page, p, i, whole, (over, under), grid.h);
        }
        if let Some((y, 0, 0)) = seen(y + grid.h + 6, 18) {
            let (name, when) = title(&p.clips[i].path);
            let time = when.as_deref().and_then(|w| w.rsplit_once(' ')).map(|(_, time)| time.to_string());
            let color = if i == p.sel { N::fg() } else { N::dim() };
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

/// The clip `i`, of which `r` is seen: all but `cut` px at its top and bottom.
fn card(page: &mut Page, p: &Panel, i: usize, r: Rect, cut: (u32, u32), full: u32) {
    let clip = &p.clips[i];
    let act = Act::Card(i as u16);
    let whole = cut == (0, 0);
    if i == p.sel {
        let up = if cut.0 == 0 { 3 } else { 0 };
        let down = if cut.1 == 0 { 3 } else { 0 };
        page.panel(Rect::new(r.x - 3, r.y - up, r.w + 6, r.h + up + down), N::accent(), 13.0);
    }
    let found = p.found.get(&clip.path).and_then(|f| f.as_ref());
    let playing = p.glance.as_ref().filter(|g| g.clip == i).and_then(|g| g.frame.as_ref().map(|f| (f, g.size)));
    match playing.or(found.map(|f| (&f.1, STILL))) {
        Some((px, (sw, sh))) => {
            let (px, sh) = if whole { (px.clone(), sh) } else { cropped(px, (sw, sh), cut.0, cut.1, full) };
            page.items.push(Item::Cover { rect: r, radius: 10.0, sw, sh, px, dim: 0.0, fade: None });
        }
        None => {
            // Not see-through to the rim behind it.
            page.panel(r, N::solid(N::bg()), 10.0);
            page.panel(r, N::hover_tint(), 10.0);
        }
    }
    if whole {
        let white = [255, 255, 255, 235];
        if clip.starred {
            page.items.push(Item::Icon { rect: Rect::new(r.right() - 24, r.y + 9, 15, 15), icon: Icon::Star, color: white });
        }
        if let Some((of, _)) = found {
            let at = Rect::new(r.right() - 46, r.bottom() - 26, 38, 18);
            page.panel(at, [0, 0, 0, 150], 6.0);
            let s = of.length.round() as u64;
            page.text(at, &format!("{}:{:02}", s / 60, s % 60), white, 11.0, HAlign::Center);
        }
        if page.over(act) {
            let at = Rect::new(r.x + 8, r.bottom() - 26, 58, 18);
            page.panel(at, [0, 0, 0, 150], 6.0);
            page.text(at, &size(clip.bytes), white, 11.0, HAlign::Center);
        }
    }
    page.hit(r, r, act);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(name: &str, starred: bool) -> Kept {
        Kept { path: format!("/c/{name}.mp4").into(), saved: 0, bytes: 1, starred }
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
        let grid = Grid::new(&some(), 648);
        let heads: Vec<_> = grid.heads.iter().map(|h| (h.1.as_str(), h.2.as_str())).collect();
        assert_eq!(heads, [("Favourites", ""), ("24 Dec", ""), ("Other videos", "holiday"), ("23 Dec", "Portal")]);
    }

    #[test]
    fn up_and_down_go_to_the_nearest_in_the_next_row_and_stop_at_the_ends() {
        let grid = Grid::new(&some(), 648);
        // One favourite, three of a day, and two groups of one in a row.
        assert_eq!([0, 1, 2, 3, 5].map(|i| grid.beside(i, true)), [1, 4, 5, 5, 5]);
        assert_eq!([0, 3, 4, 5].map(|i| grid.beside(i, false)), [0, 0, 1, 2]);
    }

    #[test]
    fn days_of_few_clips_share_a_row_and_no_two_clips_a_place() {
        for days in [vec![1, 1, 1, 1], vec![2, 1, 2, 2], vec![1, 3, 1, 7, 1, 1], vec![4, 2]] {
            let of_day = |(d, n): (usize, &usize)| (0..*n).map(move |k| clip(&format!("A 2026-12-{:02} 12-00-{k:02}", 28 - d), false)).collect::<Vec<_>>();
            let clips: Vec<Kept> = days.iter().enumerate().flat_map(of_day).collect();
            let grid = Grid::new(&clips, 648);
            let mut order = grid.at.iter().map(|&(x, y)| (y, x)).collect::<Vec<_>>();
            order.dedup();
            assert!(order.len() == clips.len() && order.is_sorted(), "{days:?}: {order:?}");
            assert!(grid.at.iter().all(|&(x, y)| x + grid.w <= 648 && y + grid.h <= grid.all), "{days:?}");
            assert_eq!(grid.heads.len(), days.len());
        }
        assert_eq!(Grid::new(&some()[4..], 648).at.iter().map(|a| a.1).collect::<Vec<_>>(), [HEAD, HEAD]);
    }

    #[test]
    fn it_scrolls_no_further_than_needed_and_never_past_its_end() {
        let clips: Vec<Kept> = (0..60).map(|i| clip(&format!("A 2026-12-24 12-00-{i:02}"), false)).collect();
        let grid = Grid::new(&clips, 648);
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
