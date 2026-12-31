//! Where the entries of a view lie: in lines of `across`, each section on lines of its own
//! under a heading. The scrolling counts lines, a heading being one. Lines run across and follow
//! each other downwards, or run downwards and follow each other sideways.

use std::ops::Range;

use qxtui::widgets::vscroll::Scroll;
use qxtui::{Point, Rect, Size};

#[derive(Clone, Copy)]
struct Section {
    /// Its first entry.
    start: usize,
    /// The line of its heading, or of its first entries when it has none.
    line: usize,
    /// The row its first line begins on, from the top of the first.
    top: i32,
}

/// What stands on a line.
#[derive(Debug, PartialEq, Eq)]
pub enum Line {
    /// The heading of the section with this number.
    Head(usize),
    Entries(Range<usize>),
}

/// Which entries stand on which line.
pub struct Lines {
    /// Never empty.
    sections: Vec<Section>,
    headed: bool,
    len: usize,
    across: usize,
    /// Rows of a heading and of a line of entries.
    high: (i32, i32),
}

impl Lines {
    /// `starts`: the first entry of each section, none where there are no headings.
    pub fn new(starts: impl IntoIterator<Item = usize>, len: usize, across: usize) -> Lines {
        Lines::sized(starts, len, across, (1, 1))
    }

    fn sized(
        starts: impl IntoIterator<Item = usize>,
        len: usize,
        across: usize,
        high: (i32, i32),
    ) -> Lines {
        let mut starts: Vec<usize> = starts.into_iter().filter(|&start| start < len).collect();
        let headed = !starts.is_empty() && high.0 > 0;
        if starts.is_empty() {
            starts.push(0);
        }
        let (mut line, mut top) = (0, 0);
        let ends = starts.iter().skip(1).copied().chain([len]);
        let sections = (starts.iter().copied().zip(ends))
            .map(|(start, end)| {
                let section = Section { start, line, top };
                let rows = (end - start).div_ceil(across);
                line += usize::from(headed) + rows;
                top += i32::from(headed) * high.0 + rows as i32 * high.1;
                section
            })
            .collect();
        Lines { sections, headed, len, across, high }
    }

    fn end(&self, section: usize) -> usize {
        self.sections.get(section + 1).map_or(self.len, |next| next.start)
    }

    /// How many lines there are.
    pub fn count(&self) -> usize {
        let last = self.sections.len() - 1;
        let rows = (self.end(last) - self.sections[last].start).div_ceil(self.across);
        self.sections[last].line + usize::from(self.headed) + rows
    }

    fn section_of_line(&self, line: usize) -> usize {
        self.sections.partition_point(|section| section.line <= line).saturating_sub(1)
    }

    /// The line the entry `at` stands on.
    pub fn line_of(&self, at: usize) -> usize {
        let index = self.sections.partition_point(|section| section.start <= at).saturating_sub(1);
        let section = self.sections[index];
        section.line + usize::from(self.headed) + (at - section.start) / self.across
    }

    pub fn line(&self, line: usize) -> Line {
        let index = self.section_of_line(line);
        let section = self.sections[index];
        let Some(row) = (line - section.line).checked_sub(usize::from(self.headed)) else {
            return Line::Head(index);
        };
        let start = section.start + row * self.across;
        Line::Entries(start.min(self.len)..self.end(index).min(start + self.across))
    }

    /// The row `line` begins on; past the last line, the row behind it.
    pub fn top(&self, line: usize) -> i32 {
        let line = line.min(self.count());
        let index = self.section_of_line(line);
        let section = self.sections[index];
        let past = (line - section.line) as i32;
        match self.headed && past > 0 {
            true => section.top + self.high.0 + (past - 1) * self.high.1,
            false => section.top + past * self.high.1,
        }
    }

    /// The line on the row `row`, which may be past the last.
    pub fn line_at(&self, row: i32) -> usize {
        let index = self.sections.partition_point(|section| section.top <= row).saturating_sub(1);
        let section = self.sections[index];
        let mut past = (row - section.top).max(0);
        if self.headed {
            if past < self.high.0 {
                return section.line;
            }
            past -= self.high.0;
        }
        section.line + usize::from(self.headed) + (past / self.high.1) as usize
    }

    /// The entry a line above or below `at`, as near its column as that line allows. From
    /// the first and the last line it is the first and the last entry.
    pub fn beside(&self, at: usize, down: bool) -> usize {
        let line = self.line_of(at);
        let column = match self.line(line) {
            Line::Entries(entries) => at - entries.start,
            Line::Head(_) => 0,
        };
        let count = self.count();
        let mut next = line;
        loop {
            next = match down {
                true if next + 1 < count => next + 1,
                false if next > 0 => next - 1,
                true => return self.len.saturating_sub(1),
                false => return 0,
            };
            if let Line::Entries(entries) = self.line(next) {
                return (entries.start + column).min(entries.end - 1);
            }
        }
    }
}

/// How large a view draws what it shows.
#[derive(Clone, Copy)]
pub struct Shape {
    /// Rows above the entries that stay as they scroll.
    pub head: i32,
    pub left: i32,
    pub pitch: Size,
    /// The part of `pitch` between entries, where a click is on none.
    pub gap: Size,
    pub across: usize,
    /// Rows of a section's heading; none where a heading takes no line of its own.
    pub heading: i32,
    /// The lines run downwards from `head` and follow each other sideways, with so many cells
    /// of them in view.
    pub sideways: Option<i32>,
}

impl Shape {
    pub fn lay(self, starts: impl IntoIterator<Item = usize>, len: usize) -> Flow {
        let along = if self.sideways.is_some() { self.pitch.w } else { self.pitch.h };
        let lines = Lines::sized(starts, len, self.across, (self.heading, along));
        Flow { shape: self, lines }
    }
}

/// Where a view's entries go.
pub struct Flow {
    pub shape: Shape,
    pub lines: Lines,
}

impl Flow {
    /// The row of the widget that `line` begins on, scrolled by `offset` lines.
    pub fn y(&self, line: usize, offset: i32) -> i32 {
        self.shape.head + self.lines.top(line) - self.scrolled(offset)
    }

    /// The row of all there is that is first to show.
    pub fn scrolled(&self, offset: i32) -> i32 {
        self.lines.top(usize::try_from(offset).unwrap_or(0))
    }

    /// The room of the entry `at`.
    pub fn rect(&self, at: usize, offset: i32) -> Rect {
        let line = self.lines.line_of(at);
        let along = match self.lines.line(line) {
            Line::Entries(entries) => (at - entries.start) as i32,
            Line::Head(_) => 0,
        };
        let Shape { head, left, pitch, gap, sideways, .. } = self.shape;
        let (x, y) = match sideways {
            Some(_) => {
                (left + self.lines.top(line) - self.scrolled(offset), head + along * pitch.h)
            }
            None => (left + along * pitch.w, self.y(line, offset)),
        };
        Rect::new(x, y, pitch.w - gap.w, pitch.h - gap.h)
    }

    /// The entry on the widget's cell (x, y).
    pub fn at(&self, x: i32, y: i32, offset: i32) -> Option<usize> {
        let Shape { head, left, pitch, gap, across, sideways, .. } = self.shape;
        let (x, y) = (x - left, y - head);
        if x < 0 || y < 0 {
            return None;
        }
        // along a line, and from one line to the next
        let ((along, long, air), (to, high, between)) = match sideways {
            Some(_) => ((y, pitch.h, gap.h), (x, pitch.w, gap.w)),
            None => ((x, pitch.w, gap.w), (y, pitch.h, gap.h)),
        };
        let place = along / long;
        if place >= across as i32 || along % long >= long - air {
            return None;
        }
        let to = to + self.scrolled(offset);
        let line = self.lines.line_at(to);
        if line >= self.lines.count() || to - self.lines.top(line) >= high - between {
            return None;
        }
        let Line::Entries(entries) = self.lines.line(line) else { return None };
        let at = entries.start + place as usize;
        (at < entries.end).then_some(at)
    }

    /// The widget's cell that the first cell of all there is lies on, scrolled by `offset` lines.
    pub fn origin(&self, offset: i32) -> Point {
        let Shape { head, left, sideways, .. } = self.shape;
        let gone = self.scrolled(offset);
        match sideways {
            Some(_) => Point::new(left - gone, head),
            None => Point::new(left, head - gone),
        }
    }

    /// The entries that `area` touches, line by line. It is counted from the first cell of all
    /// there is, wherever that has been scrolled to.
    pub fn touched(&self, area: Rect) -> Vec<Range<usize>> {
        let Shape { pitch, gap, across, sideways, .. } = self.shape;
        let ((along, long, air), (to, high, between)) = match sideways {
            Some(_) => {
                ((area.y..area.bottom(), pitch.h, gap.h), (area.x..area.right(), pitch.w, gap.w))
            }
            None => {
                ((area.x..area.right(), pitch.w, gap.w), (area.y..area.bottom(), pitch.h, gap.h))
            }
        };
        if along.end <= 0 || to.end <= 0 || along.is_empty() || to.is_empty() {
            return Vec::new();
        }
        let from = along.start.max(0);
        // one that begins in the air after an entry doesn't touch that
        let first = from / long + i32::from(from % long >= long - air);
        let last = ((along.end - 1) / long).min(across as i32 - 1);
        if first > last {
            return Vec::new();
        }
        let from = to.start.max(0);
        let line = self.lines.line_at(from);
        let passed = from - self.lines.top(line) >= high - between;
        let end = (self.lines.line_at(to.end - 1) + 1).min(self.lines.count());
        (line + usize::from(passed)..end)
            .filter_map(|line| match self.lines.line(line) {
                Line::Entries(entries) => {
                    let end = (entries.start + last as usize + 1).min(entries.end);
                    Some(entries.start + first as usize..end).filter(|found| !found.is_empty())
                }
                Line::Head(_) => None,
            })
            .collect()
    }

    /// The scrolling, in lines.
    pub fn scroll(&self, offset: i32, height: i32) -> Scroll {
        let total = self.lines.count();
        let room = self.room(height);
        // as many as show at the end, so that the end is as far as it goes
        let visible = total - self.first_reaching(self.lines.top(total) - room);
        let lines = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
        Scroll { offset, visible: lines(visible).max(1), total: lines(total) }
    }

    /// The cells along which it scrolls, in a widget `height` rows high.
    fn room(&self, height: i32) -> i32 {
        self.shape.sideways.unwrap_or(height - self.shape.head)
    }

    /// The first line that begins on `row` or below it, or the count of them.
    fn first_reaching(&self, row: i32) -> usize {
        if row <= 0 {
            return 0;
        }
        let line = self.lines.line_at(row);
        (line + usize::from(self.lines.top(line) < row)).min(self.lines.count())
    }

    /// The scrolling that has all of the entry `at` in view, from `offset`.
    pub fn reveal(&self, offset: i32, at: usize, height: i32) -> i32 {
        let line = self.lines.line_of(at);
        // a section's first entries bring its heading along
        let from = match line.checked_sub(1).map(|above| self.lines.line(above)) {
            Some(Line::Head(_)) => line - 1,
            _ => line,
        };
        let room = self.room(height);
        let least = self.first_reaching(self.lines.top(line + 1) - room).min(line);
        offset.min(from as i32).max(least as i32)
    }

    /// Whether all of the entry `at` shows, scrolled by `offset` lines.
    pub fn sees(&self, offset: i32, at: usize, height: i32) -> bool {
        let line = self.lines.line_of(at);
        let room = self.room(height);
        usize::try_from(offset).is_ok_and(|first| first <= line)
            && self.lines.top(line + 1) - self.scrolled(offset) <= room
    }

    /// The lines that show, one cut off at the bottom among them.
    pub fn showing(&self, offset: i32, height: i32) -> Range<usize> {
        let first = usize::try_from(offset).unwrap_or(0).min(self.lines.count());
        let room = self.room(height);
        let end = self.first_reaching(self.scrolled(offset) + room).min(self.lines.count());
        first..end.max(first)
    }

    /// The entries that show.
    pub fn shown(&self, offset: i32, height: i32) -> Range<usize> {
        let mut entries =
            self.showing(offset, height).filter_map(|line| match self.lines.line(line) {
                Line::Entries(entries) => Some(entries),
                Line::Head(_) => None,
            });
        let Some(first) = entries.next() else { return 0..0 };
        let end = entries.next_back().map_or(first.end, |last| last.end);
        first.start..end
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> Flow {
        let pitch = Size::new(10, 4);
        let gap = Size::new(1, 1);
        let shape = Shape { head: 0, left: 1, pitch, gap, across: 3, heading: 1, sideways: None };
        // two sections: five entries and two
        shape.lay([0, 5], 7)
    }

    #[test]
    fn each_section_has_its_own_lines_under_a_heading() {
        let flow = grid();
        let lines: Vec<Line> = (0..flow.lines.count()).map(|n| flow.lines.line(n)).collect();
        use Line::{Entries, Head};
        assert_eq!(lines, [Head(0), Entries(0..3), Entries(3..5), Head(1), Entries(5..7)]);
        assert_eq!([0, 1, 2, 3, 4, 5].map(|n| flow.lines.top(n)), [0, 1, 5, 9, 10, 14]);
        for row in 0..14 {
            let line = flow.lines.line_at(row);
            assert!(flow.lines.top(line) <= row && row < flow.lines.top(line + 1), "{row}");
        }
        assert_eq!(flow.rect(6, 0), Rect::new(11, 10, 9, 3));
        assert_eq!(flow.rect(6, 1), Rect::new(11, 9, 9, 3));
        assert_eq!(flow.at(11, 10, 0), Some(6));
        assert_eq!(flow.at(11, 9, 1), Some(6));
        // a heading, the air under a tile, the empty rest of a line, past the end
        for (x, y) in [(1, 0), (1, 4), (21, 5), (21, 10), (1, 14), (1, 30)] {
            assert_eq!(flow.at(x, y, 0), None, "{x} {y}");
        }
    }

    #[test]
    fn scrolling_goes_to_the_end_and_brings_a_heading_along() {
        let flow = grid();
        // eight rows show the last heading and tile, and the three rows above them no line
        let scroll = flow.scroll(0, 8);
        assert_eq!((scroll.visible, scroll.total), (2, 5));
        assert_eq!(flow.scroll(0, 40).visible, 5);
        // no room at all is still one line
        assert_eq!(flow.scroll(0, -3).visible, 1);
        assert_eq!(flow.shown(0, 8), 0..5);
        assert_eq!(flow.shown(2, 8), 3..7);
        assert_eq!(flow.reveal(0, 6, 8), 3);
        // the first of a section, from below
        assert_eq!(flow.reveal(4, 5, 8), 3);
        assert_eq!(flow.reveal(4, 0, 8), 0);
        assert_eq!(flow.reveal(0, 1, 8), 0);
    }

    #[test]
    fn up_and_down_step_over_headings() {
        let lines = Lines::new([0, 5], 7, 3);
        assert_eq!([0, 2, 4, 6].map(|at| lines.beside(at, true)), [3, 4, 6, 6]);
        assert_eq!([0, 4, 5, 6].map(|at| lines.beside(at, false)), [0, 1, 3, 4]);
        let flat = Lines::new([], 7, 3);
        assert_eq!([1, 5, 6].map(|at| flat.beside(at, true)), [4, 6, 6]);
        assert_eq!([1, 5].map(|at| flat.beside(at, false)), [0, 2]);
        assert_eq!(Lines::new([], 0, 1).beside(0, true), 0);
    }

    #[test]
    fn columns_fill_downwards_and_scroll_sideways() {
        let (pitch, gap) = (Size::new(10, 1), Size::new(1, 0));
        let sideways = Some(20);
        let shape = Shape { head: 1, left: 0, pitch, gap, across: 3, heading: 0, sideways };
        // the second section begins a column of its own, with no line for its heading
        let flow = shape.lay([0, 5], 9);
        let lines: Vec<Line> = (0..flow.lines.count()).map(|n| flow.lines.line(n)).collect();
        assert_eq!(lines, [0..3, 3..5, 5..8, 8..9].map(Line::Entries));
        assert_eq!(flow.rect(4, 0), Rect::new(10, 2, 9, 1));
        assert_eq!(flow.rect(4, 1), Rect::new(0, 2, 9, 1));
        for offset in 0..3 {
            for at in flow.shown(offset, 100) {
                let rect = flow.rect(at, offset);
                assert_eq!(flow.at(rect.x, rect.y, offset), Some(at));
                assert_eq!(flow.at(rect.right() - 1, rect.y, offset), Some(at));
            }
        }
        // over the names, between two columns, under a short column, past the last
        for (x, y) in [(0, 0), (9, 1), (10, 3), (0, 4), (45, 1)] {
            assert_eq!(flow.at(x, y, 0), None, "{x} {y}");
        }
        assert_eq!((flow.shown(0, 100), flow.shown(1, 100)), (0..5, 3..8));
        assert_eq!((flow.reveal(0, 8, 100), flow.reveal(2, 4, 100)), (2, 1));
        let scroll = flow.scroll(0, 100);
        assert_eq!((scroll.visible, scroll.total), (2, 4));
        assert_eq!(flow.touched(Rect::new(5, 1, 20, 2)), [1..3, 4..5, 6..8]);
        assert_eq!(flow.touched(Rect::new(9, 0, 1, 9)), []);
        // to the sides: the same row of the next column, or the last there is
        assert_eq!([0, 2, 4].map(|at| flow.lines.beside(at, true)), [3, 4, 6]);
        assert_eq!([4, 6, 8].map(|at| flow.lines.beside(at, false)), [1, 4, 5]);
    }

    #[test]
    fn an_area_touches_the_entries_whose_room_it_reaches() {
        let flow = grid();
        let touched = |x, y, w, h| flow.touched(Rect::new(x, y, w, h));
        assert_eq!(touched(0, 0, 30, 14), [0..3, 3..5, 5..7]);
        // the headings, the air beside and under a tile, the empty rest of a line, past the end
        for (x, y, w, h) in [
            (0, 0, 30, 1),
            (9, 1, 1, 3),
            (0, 4, 30, 1),
            (20, 5, 9, 3),
            (0, 14, 30, 9),
            (30, 0, 9, 9),
        ] {
            assert_eq!(touched(x, y, w, h), [], "{x} {y} {w} {h}");
        }
        // a corner in the air on either side of the second tile of each line
        assert_eq!(touched(9, 4, 2, 10), [4..5, 6..7]);
        for (x, y, w, h) in [(8, 3, 1, 1), (-9, -9, 10, 11)] {
            assert_eq!(
                touched(x, y, w, h).into_iter().flatten().collect::<Vec<_>>(),
                [0],
                "{x} {y} {w} {h}"
            );
        }
        assert_eq!(touched(-9, -9, 9, 9), []);
        // each cell alone says what a click on it does, however far it is scrolled
        for offset in 0..5 {
            let from = flow.origin(offset);
            for (x, y) in (0..34).flat_map(|x| (0..16).map(move |y| (x, y))) {
                let at = flow.touched(Rect::new(x - from.x, y - from.y, 1, 1));
                assert_eq!(
                    at.first().map(|at| at.start),
                    flow.at(x, y, offset),
                    "{x} {y} {offset}"
                );
            }
        }
    }

    #[test]
    fn a_row_scrolls_sideways_to_its_entries() {
        let (pitch, gap) = (Size::new(10, 3), Size::new(1, 0));
        let sideways = Some(25);
        let shape = Shape { head: 4, left: 1, pitch, gap, across: 1, heading: 1, sideways };
        let flow = shape.lay([], 6);
        assert_eq!(flow.rect(2, 0), Rect::new(21, 4, 9, 3));
        // the height of the widget says nothing about how many fit
        assert_eq!(flow.shown(0, 100), 0..3);
        assert_eq!((flow.reveal(0, 1, 100), flow.reveal(0, 4, 100)), (0, 3));
        assert_eq!(flow.at(1, 4, 3), Some(flow.scrolled(3) as usize / 10));
        assert_eq!(flow.at(1, 3, 3), None);
        assert_eq!(flow.at(10, 5, 0), None, "the gap");
    }
}
