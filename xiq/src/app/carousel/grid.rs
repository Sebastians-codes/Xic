//! The picker's wallpapers as a grid: more of them at once, each all to see.

use super::cards::{faded, grown, in_use, picture, ring, smooth, square, BARE};
use super::*;
use crate::ui::render::quad::{Paint, Within};

const APART: u32 = 10;

/// Which wallpapers the grid shows, and how one moves between them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Grid {
    /// The first line that shows.
    first: usize,
    across: usize,
    pub lines: usize,
}

impl Grid {
    pub fn new(across: usize, lines: usize) -> Self {
        Self { first: 0, across, lines: lines.max(1) }
    }

    /// As many lines as there is room for in `h`, in a panel that leaves it `w`.
    pub fn filling(across: usize, w: u32, h: u32) -> Self {
        let line = Self::new(across, 1).cell(w).1 + APART;
        Self::new(across, ((h + APART) / line) as usize)
    }

    /// How high it is in a panel that leaves it `w`.
    pub fn height(&self, w: u32) -> u32 {
        self.lines as u32 * (self.cell(w).1 + APART) - APART
    }

    fn cell(&self, w: u32) -> (u32, u32) {
        let n = self.across as u32;
        let cw = (w - APART * (n - 1)) / n;
        (cw, cw * THUMB_H / THUMB_W)
    }

    /// Scrolls to where wallpaper `sel` shows.
    pub fn reveal(&mut self, sel: usize) {
        let line = sel / self.across;
        self.first = self.first.clamp((line + 1).saturating_sub(self.lines), line);
    }

    /// Those that show, of `n`.
    pub fn shown(&self, n: usize) -> std::ops::Range<usize> {
        let from = self.first * self.across;
        from.min(n)..(from + self.lines * self.across).min(n)
    }

    /// Which one is `lines` below `sel`, of `n`: on the first and the last line
    /// it stays.
    pub fn below(&self, sel: usize, lines: i32, n: usize) -> usize {
        let last = n.saturating_sub(1);
        let line = (sel / self.across) as i32 + lines;
        let line = line.clamp(0, (last / self.across) as i32) as usize;
        (line * self.across + sel % self.across).min(last)
    }

    /// The line and column of `i`, and the first line that shows.
    pub fn place(&self, i: usize) -> ((f32, f32), f32) {
        (((i % self.across) as f32, (i / self.across) as f32), self.first as f32)
    }

    /// The cards in `area`. The rim glides from one to the next beneath them,
    /// and those it is near are the brighter; as the grid scrolls, lines fade
    /// out at its ends and others in.
    pub fn draw(&self, c: &Carousel, wall: &WallSettings, area: Rect, hover: Option<Target>, items: &mut Vec<Item>, hits: &mut Vec<Hit>) {
        let (cw, ch) = self.cell(area.w);
        let (cw, ch, apart) = (cw as f32, ch as f32, APART as f32);
        let (x0, y0) = (area.x as f32, area.y as f32);
        let within = Within { from: (x0 - 40.0, y0 - 8.0), to: (area.right() as f32 + 40.0, area.bottom() as f32 + 8.0), soft: (1.0, 5.0) };
        let (down, (rx, ry)) = (c.down.value(), (c.at.0.value(), c.at.1.value()));
        let at = |column: f32, line: f32| square(x0 + column * (cw + apart), y0 + (line - down) * (ch + apart), cw, ch);
        let come = c.came(0.0);
        ring(c, at(rx, ry), 10.0, within, items);
        items.push(Item::Quad { at: grown(at(rx, ry), 3.0), radius: 13.0, paint: Paint::Flat(faded(N::accent(), come)), rim: BARE, within, over: None });
        let from = down.max(0.0) as usize * self.across;
        for i in from..(from + (self.lines + 1) * self.across).min(c.paths.len()) {
            let ((column, line), _) = self.place(i);
            // Lines that leave, and those that are not yet all there.
            let out = (down - line).max(line + 1.0 - down - self.lines as f32).max(0.0);
            // They come up one after the other.
            let came = c.came(column + line - down);
            let there = came * (1.0 - smooth(0.0, 0.85, out));
            if there <= 0.01 {
                continue;
            }
            let at = at(column, line).map(|(x, y)| (x, y + (1.0 - came) * 60.0));
            let target = Target::WallThumb(i as u16);
            let over = hover == Some(target);
            let rim = if over && i != c.sel { (3.0, N::dot()) } else { BARE };
            let near = 1.0 - smooth(0.2, 1.3, (column - rx).hypot(line - ry));
            let dim = if over { 0.0 } else { 0.32 * (1.0 - near) } + c.behind(i);
            picture(c, i, at, 10.0, false, (dim, there), rim, (&within, None), items);
            if Some(&c.paths[i]) == wall.current.as_ref() {
                in_use(at, there, within, items);
            }
            if out < 0.5 {
                let (x, y) = (at[0].0 as u32, at[0].1.max(y0) as u32);
                let all = Rect::new(x, y, cw as u32, (at[2].1.min(area.bottom() as f32) as u32).saturating_sub(y));
                hits.push(Hit { area: all, track: all, target });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grid_follows_the_selection() {
        let mut g = Grid::new(5, 3);
        let mut sel = 2;
        for (lines, to, shown) in [(1, 7, 0..15), (1, 12, 0..15), (1, 17, 5..20), (5, 22, 10..23), (-1, 17, 10..23), (-2, 7, 5..20), (-9, 2, 0..15)] {
            sel = g.below(sel, lines, 23);
            g.reveal(sel);
            assert_eq!((sel, g.shown(23)), (to, shown));
        }
        let g = Grid::new(5, 3);
        assert_eq!(g.below(4, 9, 23), 22, "the last line is short: its last");
        assert_eq!(g.shown(4), 0..4);
        assert_eq!((g.below(0, 1, 0), g.shown(0)), (0, 0..0));
    }

    #[test]
    fn it_has_as_many_lines_as_there_is_room_for() {
        for (across, w, h) in [(1, 300, 700), (6, 1800, 800), (5, 1000, 90)] {
            let g = Grid::filling(across, w, h);
            let more = Grid { lines: g.lines + 1, ..g };
            assert!((g.height(w) <= h || g.lines == 1) && more.height(w) > h, "{g:?}");
        }
    }
}
