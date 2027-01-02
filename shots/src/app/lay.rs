//! Where all stands that is not the picture: the buttons above it, the tools beside it, and at its
//! right what there is to set and the layers. In a small window they lie above it, one below the other.
//! Pure.

use std::ops::Range;

use qxtui::Rect;
use qxtui::render::width;

use super::Act;
use super::dial::Dial;
use super::ink::USED;
use super::signs::Draws;
use super::tools::{GROUPS, MANY, PICKS, TELLS, Tool};
use crate::filter::{FILTERS, Filter};
use crate::letters::STANDS;
use crate::save::FORMATS;
use crate::shape::Turn;
use crate::stand::GROUNDS;
use crate::tune::LOOKS;

pub const MARGIN: i32 = 1;
/// The columns of a tool's sign, and its rows where there is room.
const TOOL: [i32; 2] = [4, 2];
/// The columns of the tools beside the picture, and of the panel.
const TOOLS: i32 = 2 * TOOL[0] + 2;
const PANEL: i32 = 40;
/// Those the name of something has before what it is set to.
const LABEL: i32 = 8;
/// Of a dial: those of its name, and those of what it says.
pub const NAME: i32 = 11;
pub const SAYS: i32 = 6;
/// The least a dial takes, and the gap between two columns of them.
const DIAL: i32 = 28;
/// The same where it has no way to be slid along, but is pulled by what it says.
const BARE: i32 = 15;
/// The fewest and the most rows of the wheel a colour is mixed on. It is as wide as it is high.
const WHEEL: [i32; 2] = [7, 10];
const GAP: i32 = 3;
/// The rows for what there is to set, above the picture.
const OPTIONS: i32 = 5;
/// The rows of a layer, and the columns of its eye and of its small picture.
pub const LAYER: i32 = 2;
pub const EYE: i32 = 3;
pub const THUMB: i32 = 6;
/// The least that the layers take in the panel: what is above them, three of them, what is below.
const STACK: i32 = 4 + 3 * LAYER + 2;

/// What a piece that is cut can be like: how wide it is for its height. The first is as one draws it.
pub const RATIOS: [[i32; 2]; 6] = [[0, 0], [1, 1], [5, 4], [4, 3], [3, 2], [16, 9]];

const TURNS: [(Turn, Draws); 4] = [
    (Turn::Left, Draws::Left),
    (Turn::Right, Draws::Right),
    (Turn::Mirror, Draws::Mirror),
    (Turn::Flip, Draws::Flip),
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Thing {
    Tool(Tool),
    /// What is beside it is called so.
    Label(&'static str),
    /// What the part of the panel below it is for.
    Head(&'static str),
    Color(usize),
    /// Takes a colour from the picture.
    Pick,
    /// What a colour is mixed on; how it looks then, how one writes it, and those one had before.
    Wheel,
    Swatch,
    Code,
    Used(usize),
    Wide(usize),
    /// One of the two ways the tool has: the other one or not.
    Way(bool),
    /// One of the ways to choose a piece.
    By(usize),
    Ratio(usize),
    /// What it is saved as, and what its file tells beside that.
    Format(usize),
    Keeps(usize),
    /// What that is in this case, and how large the file is.
    Tells,
    Weight,
    Dial(Dial),
    /// One of the small pictures of a dial, its name in the last row.
    Small(Dial, usize),
    /// How much there is of each light.
    Lights,
    /// The line one bends, which of them, and where its chosen place is.
    Curve,
    Line(usize),
    Place,
    /// How large what comes of it is, in figures.
    Figures,
    Hint,
    /// Something to press, by its name or its sign.
    Button(Act, &'static str),
    Sign(Act, Draws),
    /// What the picture is called, and how near it is looked at.
    Title,
    Near,
    /// How the chosen layer lies over the others.
    Blend,
    /// The font a text is written with, how its letters are, and where its lines stand.
    Font,
    Bold,
    Leans,
    Stands(usize),
    /// A layer, whether it is seen, and its mask. Of a group whether one sees what is in it.
    Layer(usize),
    Fold(usize),
    Eye(usize),
    Mask(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    #[default]
    Top,
    Tools,
    Panel,
}

/// What of the window each part has.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    /// The tools are left of the picture and the panel is right of it.
    pub is_wide: bool,
    pub has_menu: bool,
    pub has_top: bool,
    /// Columns where it is wide, else rows; of none there are no such.
    pub tools: i32,
    pub panel: i32,
}

/// A layer in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub nth: usize,
    pub has_mask: bool,
    pub is_group: bool,
}

/// What the layout depends on, beside the room there is.
#[derive(Clone, Debug, Default)]
pub struct Shows {
    pub tools: Option<[Tool; 2]>,
    /// Which of a tool's dials is chosen: where there is no room for all, it is there.
    pub dial: usize,
    /// The filter that is chosen.
    pub filter: Option<Filter>,
    /// A piece is chosen with the wand.
    pub has_wand: bool,
    /// The layers of the list, the highest first; and how many of them are out of sight above those that
    /// are seen.
    pub layers: Vec<Row>,
    pub first: usize,
    /// A window without room for both has the layers and not what there is to set.
    pub lists: bool,
}

impl Plan {
    pub fn of(w: i32, h: i32, has_panel: bool) -> Self {
        let (has_menu, has_top) = (h >= 12, h >= 15);
        if w >= 104 && h >= 28 {
            let panel = if has_panel { PANEL } else { 0 };
            return Self { is_wide: true, has_menu, has_top, tools: TOOLS, panel };
        }
        let rows = if h >= 20 { (MANY as i32 * 3 + w - 3) / (w - 2).max(1) } else { 1 };
        let panel = if has_panel && h >= 23 { OPTIONS + 2 } else { 0 };
        Self { is_wide: false, has_menu, has_top, tools: rows.clamp(1, 2), panel }
    }
}

/// A part of the window as it stands.
#[derive(Clone, Debug, Default)]
pub struct Laid {
    pub all: Vec<(Rect, Thing)>,
    /// What lies on a ground of its own.
    pub cards: Vec<Rect>,
    /// How many layers there is room for, however many there are.
    pub rows: usize,
}

impl Laid {
    pub fn of(side: Side, plan: Plan, [w, h]: [i32; 2], shows: &Shows) -> Self {
        let mut laid = Self::default();
        let Some([_, subject]) = shows.tools else { return laid };
        match side {
            Side::Top => laid.top(w),
            Side::Tools if plan.is_wide => laid.tools_beside(w, h),
            Side::Tools => laid.tools_above(w, h),
            Side::Panel if plan.is_wide => laid.panel(w, h, subject, shows),
            Side::Panel if shows.lists => {
                laid.stack_above(Rect::new(MARGIN, 1, w - 2, h - 2), shows)
            }
            Side::Panel => {
                laid.options_above(Rect::new(MARGIN, 1, w - 2 * MARGIN, h - 2), subject, shows);
            }
        }
        // what there is no room for is left out
        laid.all.retain(|(area, _)| area.right() <= w && area.bottom() <= h && area.x >= 0);
        laid
    }

    #[cfg(test)]
    pub fn place(&self, of: Thing) -> Option<Rect> {
        self.all.iter().find(|(_, thing)| *thing == of).map(|(area, _)| *area)
    }

    fn put(&mut self, x: i32, y: i32, w: i32, h: i32, thing: Thing) {
        self.all.push((Rect::new(x, y, w, h), thing));
    }

    /// A button as wide as its name takes. Answers where the next one can begin.
    fn button(&mut self, x: i32, y: i32, act: Act, name: &'static str) -> i32 {
        let wide = width::of_text(name) + 4;
        self.put(x, y, wide, 1, Thing::Button(act, name));
        x + wide + 1
    }

    fn top(&mut self, w: i32) {
        let mut x = MARGIN;
        for (act, draws) in [(Act::Back, Draws::Back), (Act::Again, Draws::Again)] {
            self.put(x, 0, 4, 1, Thing::Sign(act, draws));
            x += 4;
        }
        if w >= 60 {
            self.put(x, 0, 4, 1, Thing::Sign(Act::LookBack, Draws::Eye));
            x += 4;
        }
        let mut end = w - MARGIN;
        for (act, name) in [(Act::Save, "Save"), (Act::Copy, "Copy")] {
            let wide = width::of_text(name) + 4;
            if end - wide < x {
                break;
            }
            end -= wide;
            self.put(end, 0, wide, 1, Thing::Button(act, name));
            end -= 1;
            if act == Act::Save && w >= 60 {
                end -= 4;
                self.put(end, 0, 4, 1, Thing::Sign(Act::Take(Tool::Save), Draws::More));
                end -= 1;
            }
        }
        if w >= 50 {
            end -= 5;
            self.put(end, 0, 4, 1, Thing::Sign(Act::Panel, Draws::Panel));
        }
        if w >= 72 {
            for (wide, thing) in [
                (4, Thing::Sign(Act::Whole, Draws::Whole)),
                (4, Thing::Sign(Act::Nearer(true), Draws::Plus)),
                (7, Thing::Near),
                (4, Thing::Sign(Act::Nearer(false), Draws::Minus)),
            ] {
                end -= wide;
                self.put(end, 0, wide, 1, thing);
            }
            end -= 2;
        }
        if end - x > 8 {
            self.put(x + 1, 0, end - x - 2, 1, Thing::Title);
        }
    }

    fn tools_beside(&mut self, w: i32, h: i32) {
        let rows: i32 =
            GROUPS.iter().map(|group| group.len() as i32).map(|many| (many + 1) / 2).sum();
        let gaps = GROUPS.len() as i32 - 1;
        let high = if rows * TOOL[1] + gaps + 2 <= h { TOOL[1] } else { 1 };
        let mut y = 1;
        for group in GROUPS {
            let many = group.len() as i32;
            for (nth, at) in (0..).zip(group) {
                let (x, y) = (1 + nth % 2 * TOOL[0], y + nth / 2 * high);
                self.put(x, y, TOOL[0], high, Thing::Tool(Tool::ALL[at].0));
            }
            y += (many + 1) / 2 * high + 1;
        }
        self.cards.push(Rect::new(0, 0, w, y.min(h)));
    }

    fn tools_above(&mut self, w: i32, h: i32) {
        let room = w - 2 * MARGIN;
        let in_row = (MANY as i32).div_euclid(h) + i32::from(MANY as i32 % h > 0);
        let wide = (room / in_row.max(1)).clamp(2, 4);
        for (nth, (tool, ..)) in (0..MANY as i32).zip(Tool::ALL) {
            self.put(MARGIN + nth % in_row * wide, nth / in_row, wide, 1, Thing::Tool(tool));
        }
    }

    fn panel(&mut self, w: i32, h: i32, subject: Tool, shows: &Shows) {
        let (x, inner) = (2, w - 4);
        self.put(x, 1, inner, 1, Thing::Head(subject.name()));
        let room = h - 3 - STACK - 2;
        let from = self.all.len();
        self.options(Rect::new(x, 3, inner, room), subject, shows);
        // what there is no room for is not there, and does not lie on the layers either
        let foot = 3 + room;
        self.all.retain(|(area, thing)| matches!(thing, Thing::Head(_)) || area.bottom() <= foot);
        let foot = self.all[from.min(self.all.len())..].iter().map(|(area, _)| area.bottom()).max();
        // the layers stay where they are as one goes from tool to tool, where that can be
        let foot = foot.unwrap_or(4).max((h - STACK - 2).min(22));
        self.cards.push(Rect::new(0, 0, w, foot + 1));
        self.cards.push(Rect::new(0, foot + 1, w, h - foot - 1));
        self.stack(Rect::new(x, foot + 2, inner, h - foot - 3), shows);
    }

    /// The layers, the highest first, what is set of the chosen one, and what can be done with it.
    fn stack(&mut self, Rect { x, y, w, h }: Rect, shows: &Shows) {
        self.put(x, y, w, 1, Thing::Head("layers"));
        let half = 13;
        self.put(x, y + 2, half, 1, Thing::Blend);
        self.put(x + half + 1, y + 2, w - half - 1, 1, Thing::Dial(Dial::Much));
        let rows = (h - 6) / LAYER;
        self.list([x, y + 4, w], rows, LAYER, shows);
        let acts = [
            (Act::New, Draws::Plus),
            (Act::Mask, Draws::Mask),
            (Act::Double, Draws::Double),
            (Act::Merge, Draws::Merge),
            (Act::Order(true), Draws::Up),
            (Act::Order(false), Draws::Down),
            (Act::Remove, Draws::Delete),
        ];
        let wide = w / acts.len() as i32;
        for (nth, (act, draws)) in (0..).zip(acts) {
            self.put(x + nth * wide, y + h - 1, wide, 1, Thing::Sign(act, draws));
        }
    }

    fn list(&mut self, [x, y, w]: [i32; 3], rows: i32, high: i32, shows: &Shows) {
        self.rows = rows.max(0) as usize;
        for (row, of) in (0..rows).zip(shows.layers.iter().skip(shows.first)) {
            let (y, nth) = (y + row * high, of.nth);
            self.put(x, y, EYE, high, Thing::Eye(nth));
            let mask = if of.has_mask { THUMB } else { 0 };
            let fold = match of.is_group {
                true if high == LAYER => THUMB,
                true => 2,
                false => 0,
            };
            if fold > 0 {
                self.put(x + EYE, y, fold, high, Thing::Fold(nth));
            }
            self.put(x + EYE + fold, y, w - EYE - fold - mask, high, Thing::Layer(nth));
            if mask > 0 {
                self.put(x + w - mask, y, mask, high, Thing::Mask(nth));
            }
        }
    }

    fn stack_above(&mut self, Rect { x, y, w, h }: Rect, shows: &Shows) {
        if w < 44 {
            return self.list([x, y, w], h, 1, shows);
        }
        let side = (w / 3).clamp(20, 36);
        self.list([x, y, w - side - 2], h, 1, shows);
        let x = x + w - side;
        self.put(x, y, side, 1, Thing::Dial(Dial::Much));
        self.put(x, y + 1, 13, 1, Thing::Blend);
        let acts = [
            (Act::New, Draws::Plus),
            (Act::Mask, Draws::Mask),
            (Act::Merge, Draws::Merge),
            (Act::Order(true), Draws::Up),
            (Act::Order(false), Draws::Down),
            (Act::Remove, Draws::Delete),
        ];
        for (nth, (act, draws)) in (0..).zip(acts) {
            self.put(x + nth * (side / 6), y + 3, side / 6, 1, Thing::Sign(act, draws));
        }
    }

    /// What there is to set, in a column of its own.
    fn options(&mut self, Rect { x, y, w, h }: Rect, tool: Tool, shows: &Shows) {
        let at = shows.dial;
        match tool {
            Tool::Move => {
                self.dials(tool, (x, y, w), 2, 0);
                self.ways(x, y + 3, tool);
                let next = self.button(x, y + 5, Act::Fit, "Fit");
                let next = self.button(next, y + 5, Act::Flip(true), "Mirror");
                self.button(next, y + 5, Act::Flip(false), "Flip");
                self.put(x, y + 7, w, 2, Thing::Hint);
            }
            Tool::Select => {
                self.picks(x, y, w);
                let y = if shows.has_wand && h >= 13 {
                    self.ways(x, y + 2, tool);
                    y + 2
                } else {
                    y
                };
                self.dials(tool, (x, y + 2, w), 2, 0);
                let next = self.button(x, y + 5, Act::PickAll, "All");
                let next = self.button(next, y + 5, Act::PickNone, "None");
                self.button(next, y + 5, Act::PickTurn, "Turn round");
                let next = self.button(x, y + 7, Act::Mask, "Mask");
                let next = self.button(next, y + 7, Act::Carve(false), "Copy");
                self.button(next, y + 7, Act::Carve(true), "Cut out");
                self.put(x, y + 9, w, if shows.has_wand { 3 } else { 2 }, Thing::Hint);
            }
            Tool::Cut => {
                self.put(x, y, w, 2, Thing::Figures);
                self.ratios(x, y + 3, w);
                self.turns(x, y + 5);
                self.dials(tool, (x, y + 7, w), 4, 0);
                self.put(x, y + 12, w, 2, Thing::Hint);
            }
            Tool::Light => {
                // where there are not enough rows, one does without seeing what there is of each light
                let lights = if h >= 16 { 5 } else { 0 };
                if lights > 0 {
                    self.put(x, y, w, 4, Thing::Lights);
                }
                let room = (h - lights - 1).clamp(1, 10);
                self.dials(tool, (x, y + lights, w), room, at);
                self.resets(x, y + lights + room + (h - lights - room - 1).clamp(0, 1));
            }
            Tool::Curves => {
                let says = if w >= 36 { 10 } else { 0 };
                self.lines([x, y, w - says]);
                if says > 0 {
                    self.put(x + w - 9, y, 9, 1, Thing::Place);
                }
                let (gap, hints) = if h >= 12 { (2, 3) } else { (1, 0) };
                let high = (h - 2 * gap - 1 - hints).clamp(3, 12);
                self.put(x, y + gap, w, high, Thing::Curve);
                let row = y + 2 * gap + high;
                self.stretches(x, row);
                self.put(x, row + 2, w, 2, Thing::Hint);
            }
            Tool::Looks => _ = self.small(Dial::Look, LOOKS.len(), [x, y, w, 3], 4),
            Tool::Filter => {
                // four beside each other have room for their whole names
                let many = if h >= 15 { 4 } else { 5 };
                let foot = self.small(Dial::Filter, FILTERS.len(), [x, y, w, 2], many);
                for (nth, _) in shows.filter.iter().flat_map(|of| of.slides()).enumerate() {
                    let Some(filter) = shows.filter else { continue };
                    let dial = Thing::Dial(Dial::Set(filter, nth));
                    self.put(x, foot + 1 + nth as i32, w, 1, dial);
                }
            }
            Tool::Frame => {
                let foot = self.small(Dial::Ground, GROUNDS.len(), [x, y, w, 3], 4);
                self.sliders(tool, (x, foot + 1, w), 1..4);
            }
            Tool::Save => {
                let is_high = h >= 16;
                let mut row = y;
                if is_high {
                    self.put(x, y, w, 2, Thing::Figures);
                    self.put(x, y + 2, w, 1, Thing::Weight);
                    row += 4;
                }
                row = self.ways_out([x, row, w], if is_high { 2 } else { 1 });
                if is_high {
                    self.put(x, row, w, 2, Thing::Tells);
                    row += 3;
                }
                let next = self.button(x, row, Act::Export, "Save picture");
                self.button(next, row, Act::Where, "Save as…");
                let step = if is_high { 2 } else { 1 };
                self.button(x, row + step, Act::Layers, "Save with its layers");
                self.put(x, row + step + 2, w, 2, Thing::Hint);
            }
            _ => {
                let rows = i32::from(tool.has_ink())
                    + i32::from(tool.has_width())
                    + i32::from(tool.ways().is_some())
                    + if tool == Tool::Text { 3 } else { 0 };
                let foot = if tool.paints() { 7 } else { 3 };
                // what is left for the wheel, if so many rows are between the others
                let left = |step: i32| match tool.has_ink() && w > 2 * WHEEL[0] + BARE {
                    true => (h - foot - step * rows).min(WHEEL[1]).min((w - BARE - 1) / 2),
                    false => 0,
                };
                let is_close = h < 18 || left(2) < WHEEL[0] && left(1) >= WHEEL[0];
                let step = if is_close { 1 } else { 2 };
                let mut y = y + self.inks([x, y, w], tool, step);
                if tool == Tool::Text {
                    y += self.script([x, y, w], step);
                }
                if left(step) >= WHEEL[0] {
                    self.wheel([x, y, w], left(step));
                    y += left(step);
                } else if tool.has_ink() && h >= 9 {
                    y += 2 - step;
                    for nth in 0..3 {
                        self.put(x, y + nth, w, 1, Thing::Dial(Dial::Ink(nth as usize)));
                    }
                    y += 3;
                }
                if tool.paints() {
                    y += i32::from(tool.has_ink());
                    self.dials(tool, (x, y, w), 3, 0);
                    y += 3;
                }
                self.put(x, y + 1, w, 2, Thing::Hint);
            }
        }
    }

    /// The wheel, and beside it what comes of it.
    fn wheel(&mut self, [x, y, w]: [i32; 3], high: i32) {
        self.put(x, y, 2 * high, high, Thing::Wheel);
        let (x, free) = (x + w - BARE, high - WHEEL[0]);
        self.put(x, y, BARE, 2, Thing::Swatch);
        let y = y + 2 + i32::from(free > 2);
        self.put(x, y, BARE, 1, Thing::Code);
        let y = y + 1 + i32::from(free > 0);
        for nth in 0..3 {
            self.put(x, y + nth, BARE, 1, Thing::Dial(Dial::Ink(nth as usize)));
        }
        let y = y + 3 + i32::from(free > 1);
        for nth in 0..USED as i32 {
            self.put(x + nth * 3, y, 3, 1, Thing::Used(nth as usize));
        }
    }

    fn options_above(&mut self, Rect { x, y, w, h }: Rect, tool: Tool, shows: &Shows) {
        let at = shows.dial;
        let columns = ((w + GAP) / (DIAL + GAP)).clamp(1, 3);
        let wide = (w + GAP) / columns - GAP;
        let column = |nth: i32| x + nth * (wide + GAP);
        match tool {
            Tool::Cut => {
                let mut x = x;
                if columns > 1 {
                    self.put(x, y, wide, 2, Thing::Figures);
                    self.put(x, y + 3, wide, 2, Thing::Hint);
                    x = column(1);
                }
                self.ratios(x, y, wide);
                self.turns(x, y + 1);
                if columns > 2 {
                    self.dials(tool, (column(2), y, wide), 4, 0);
                } else {
                    self.dials(tool, (x, y + 3, wide), 2, at);
                }
            }
            Tool::Light => {
                let mut first = 0;
                if columns == 3 {
                    self.put(x, y, wide, h - 1, Thing::Lights);
                    self.resets(x, y + h - 1);
                    first = 1;
                }
                let room = (columns - first) * h;
                let page = at as i32 / room * room;
                for nth in first..columns {
                    let from = (page + (nth - first) * h) as usize;
                    self.sliders(tool, (column(nth), y, wide), from..from + h as usize);
                }
            }
            Tool::Curves if columns == 1 => {
                let says = if w >= 36 { 10 } else { 0 };
                self.lines([x, y, w - says]);
                if says > 0 {
                    self.put(x + w - 9, y, 9, 1, Thing::Place);
                }
                self.put(x, y + 1, w, h - 1, Thing::Curve);
            }
            Tool::Curves => {
                self.put(x, y, wide, h, Thing::Curve);
                self.lines([column(1), y, wide]);
                self.put(column(1), y + 1, 9, 1, Thing::Place);
                self.stretches(column(1), y + 3);
            }
            Tool::Looks => {
                _ = self.small(Dial::Look, LOOKS.len(), [x, y, w, h - 1], LOOKS.len() as i32);
            }
            Tool::Filter => {
                let half = FILTERS.len().div_ceil(2) as i32;
                let (many, rows) = if w >= 110 { (FILTERS.len() as i32, 2) } else { (half, 1) };
                let foot = self.small(Dial::Filter, FILTERS.len(), [x, y, w, rows], many);
                for (nth, _) in shows.filter.iter().flat_map(|of| of.slides()).enumerate() {
                    let Some(filter) = shows.filter else { continue };
                    let dial = Thing::Dial(Dial::Set(filter, nth));
                    self.put(column(nth as i32), foot, wide, 1, dial);
                }
            }
            // all of them at once, or those that the chosen one is among
            Tool::Frame if columns == 1 && at > 0 => self.sliders(tool, (x, y, w), 1..4),
            Tool::Frame => {
                let dial = if w < 90 { DIAL - 4 } else { DIAL };
                let room = if columns > 1 { w - dial - GAP } else { w };
                let many = GROUNDS.len();
                self.small(Dial::Ground, many, [x, y, room, h - 2], many as i32);
                if columns > 1 {
                    self.sliders(tool, (x + w - dial, y, dial), 1..4);
                }
            }
            Tool::Select => {
                self.picks(x, y, wide);
                self.dials(tool, (x, y + 1, wide), 2, 0);
                if shows.has_wand {
                    self.ways(x, y + 3, tool);
                }
                let next = self.button(x, y + 4, Act::Mask, "Mask");
                let next = self.button(next, y + 4, Act::Carve(false), "Copy");
                self.button(next, y + 4, Act::Carve(true), "Cut out");
                if columns > 1 {
                    self.put(column(1), y, wide, 3, Thing::Hint);
                }
            }
            Tool::Move => {
                self.dials(tool, (x, y, wide), 2, 0);
                self.ways(x, y + 2, tool);
                let next = self.button(x, y + 3, Act::Fit, "Fit");
                let next = self.button(next, y + 3, Act::Flip(true), "Mirror");
                self.button(next, y + 3, Act::Flip(false), "Flip");
                if columns > 1 {
                    self.put(column(1), y, wide, 3, Thing::Hint);
                }
            }
            Tool::Save => {
                self.ways_out([x, y, wide], 1);
                let next = self.button(x, y + h - 1, Act::Export, "Save picture");
                let next = self.button(next, y + h - 1, Act::Where, "Save as…");
                self.button(next, y + h - 1, Act::Layers, "With layers");
                if columns > 1 {
                    self.put(column(1), y, wide, 1, Thing::Weight);
                    self.put(column(1), y + 1, wide, 2, Thing::Tells);
                }
            }
            _ if tool.paints() => {
                let rows = self.inks([x, y, wide], tool, 1);
                if columns > 1 {
                    self.dials(tool, (column(1), y, wide), 3, 0);
                } else {
                    self.dials(tool, (x, y + rows, w), 3, 0);
                }
                self.put(x, y + h - 1, w, 1, Thing::Hint);
            }
            _ => {
                self.inks([x, y, wide], tool, 1);
                self.put(x, y + h - 1, w, 1, Thing::Hint);
                if tool.has_ink() && columns > 1 {
                    let mut at = column(1);
                    if tool == Tool::Text {
                        self.script([at, y, wide], 1);
                        at = column(2);
                    }
                    for nth in (0..3).filter(|_| tool != Tool::Text || columns > 2) {
                        self.put(at, y + nth, wide, 1, Thing::Dial(Dial::Ink(nth as usize)));
                    }
                }
            }
        }
    }

    /// What one draws with, each row so many below the last. Answers the rows it took.
    fn inks(&mut self, [x, y, w]: [i32; 3], tool: Tool, step: i32) -> i32 {
        let mut row = y;
        let at = x + LABEL;
        if tool.has_ink() {
            self.put(x, row, LABEL, 1, Thing::Label("colour"));
            // six, and the one taken from the picture
            let wide = if w >= LABEL + 7 * 3 + 4 { 3 } else { 2 };
            for nth in 0..7 {
                self.put(at + nth * wide, row, wide, 1, Thing::Color(nth as usize));
            }
            self.put(at + 7 * wide, row, 4, 1, Thing::Pick);
            row += step;
        }
        if tool.has_width() {
            self.put(x, row, LABEL, 1, Thing::Label(tool.width()));
            for nth in 0..3 {
                self.put(at + nth * 5, row, 5, 1, Thing::Wide(nth as usize));
            }
            row += step;
        }
        if tool.ways().is_some() {
            self.ways(x, row, tool);
            row += step;
        }
        if tool == Tool::Text {
            self.put(x, row, LABEL, 1, Thing::Label("font"));
            self.put(at, row, (w - LABEL).min(26), 1, Thing::Font);
            row += step;
        }
        row - y
    }

    /// The two ways a tool has.
    fn ways(&mut self, x: i32, y: i32, tool: Tool) {
        let Some(ways) = tool.ways() else { return };
        let label = match tool {
            Tool::Move => "corners",
            Tool::Select => "alike",
            _ => "way",
        };
        self.put(x, y, LABEL, 1, Thing::Label(label));
        let mut x = x + LABEL;
        for (name, is_other) in ways.into_iter().zip([false, true]) {
            let wide = width::of_text(name) + 2;
            self.put(x, y, wide, 1, Thing::Way(is_other));
            x += wide;
        }
    }

    /// How a text is written. Answers the rows it took.
    fn script(&mut self, [x, y, w]: [i32; 3], step: i32) -> i32 {
        let room = [x + LABEL, y, w - LABEL];
        self.put(x, y, LABEL, 1, Thing::Label("style"));
        self.words(room, &[(4, Thing::Bold), (7, Thing::Leans)]);
        self.put(x, y + step, LABEL, 1, Thing::Label("lines"));
        let stands = STANDS.iter().enumerate();
        let words: Vec<_> =
            stands.map(|(n, (_, name))| (width::of_text(name), Thing::Stands(n))).collect();
        self.words([room[0], y + step, room[2]], &words);
        2 * step
    }

    /// Words beside each other, as far apart as there is room for: each with what is free around it.
    fn words(&mut self, [mut x, y, w]: [i32; 3], words: &[(i32, Thing)]) {
        let (all, many) = (words.iter().map(|(wide, _)| wide).sum::<i32>(), words.len() as i32);
        let free = if all + 2 * many <= w { 2 } else { 1 };
        let gap = ((w - all - free * many) / (many - 1).max(1)).clamp(0, 1);
        for &(wide, thing) in words {
            let wide = wide + free;
            self.put(x, y, wide, 1, thing);
            x += wide + gap;
        }
    }

    fn picks(&mut self, x: i32, y: i32, w: i32) {
        let words: Vec<_> = PICKS
            .iter()
            .enumerate()
            .map(|(n, name)| (width::of_text(name), Thing::By(n)))
            .collect();
        self.words([x, y, w], &words);
    }

    fn ratios(&mut self, x: i32, y: i32, w: i32) {
        let words: Vec<_> = (0..RATIOS.len())
            .map(|nth| (width::of_text(&ratio(nth, false)), Thing::Ratio(nth)))
            .collect();
        self.words([x, y, w], &words);
    }

    /// As what it is saved: `step` rows between what belongs together and the next. Answers the row
    /// after that.
    fn ways_out(&mut self, [x, y, w]: [i32; 3], step: i32) -> i32 {
        let room = [x + LABEL, y, w - LABEL];
        self.put(x, y, LABEL, 1, Thing::Label("as"));
        let formats = FORMATS.iter().enumerate();
        let words: Vec<_> =
            formats.map(|(n, (_, name, _))| (width::of_text(name), Thing::Format(n))).collect();
        self.words(room, &words);
        self.dials(Tool::Save, (x, y + step, w), 2, 0);
        let y = y + 2 * step + 1;
        self.put(x, y, LABEL, 1, Thing::Label("tells"));
        let tells = TELLS.iter().enumerate();
        let words: Vec<_> =
            tells.map(|(n, (_, name))| (width::of_text(name), Thing::Keeps(n))).collect();
        self.words([room[0], y, room[2]], &words);
        y + 1
    }

    fn lines(&mut self, room: [i32; 3]) {
        let words: Vec<_> = (0..)
            .zip(crate::curve::OF)
            .map(|(nth, name)| (width::of_text(name), Thing::Line(nth)))
            .collect();
        self.words(room, &words);
    }

    fn stretches(&mut self, x: i32, y: i32) {
        let next = self.button(x, y, Act::Stretch(false), "Auto");
        let next = self.button(next, y, Act::Stretch(true), "Balance");
        self.button(next, y, Act::Straight, "Reset");
    }

    fn turns(&mut self, x: i32, y: i32) {
        self.put(x, y, LABEL, 1, Thing::Label("turn"));
        for (nth, (turn, draws)) in (0..).zip(TURNS) {
            self.put(x + LABEL + nth * 5, y, 4, 1, Thing::Sign(Act::Turn(turn), draws));
        }
    }

    fn resets(&mut self, x: i32, y: i32) {
        let next = self.button(x, y, Act::Auto, "Auto");
        self.button(next, y, Act::Reset, "Reset");
    }

    /// As many of a tool's dials as `room` has rows, with the chosen one among them.
    fn dials(&mut self, tool: Tool, at: (i32, i32, i32), room: i32, chosen: usize) {
        let first = chosen / room as usize * room as usize;
        self.sliders(tool, at, first..first + room as usize);
    }

    fn sliders(&mut self, tool: Tool, (x, y, w): (i32, i32, i32), which: Range<usize>) {
        let first = which.start;
        for (row, dial) in (y..).zip(tool.dials().into_iter().skip(first).take(which.len())) {
            self.put(x, row, w, 1, Thing::Dial(dial));
        }
    }

    /// Small pictures, `columns` of them beside each other, with their names below them. Answers the
    /// row after them.
    fn small(&mut self, dial: Dial, many: usize, [x, y, w, high]: [i32; 4], columns: i32) -> i32 {
        let gap = 1;
        let wide = ((w + gap) / columns - gap).clamp(1, 16);
        let many = many as i32;
        for nth in 0..many {
            let (column, row) = (nth % columns, nth / columns);
            let (x, y) = (x + column * (wide + gap), y + row * (high + 1));
            self.put(x, y, wide, high + 1, Thing::Small(dial, nth as usize));
        }
        y + (many + columns - 1) / columns * (high + 1)
    }
}

/// How a shape for a piece is called, standing or lying.
pub fn ratio(nth: usize, stands: bool) -> String {
    match RATIOS[nth] {
        [0, _] => "free".into(),
        [w, h] if stands => format!("{h}:{w}"),
        [w, h] => format!("{w}:{h}"),
    }
}

/// Whether a dial in `area` is pulled by what it says, as there is no room for a way.
pub fn is_bare(area: Rect) -> bool {
    area.w <= BARE
}

/// From which column to which a dial in `area` is slid. The name of a short one is short too.
pub fn track(area: Rect) -> [i32; 2] {
    let name = if area.w < DIAL - 4 { NAME - 3 } else { NAME };
    [area.x + name, (area.right() - SAYS).max(area.x + name + 1)]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tune::Knob;

    fn size(side: Side, plan: Plan, [w, h]: [i32; 2]) -> [i32; 2] {
        let rows = i32::from(plan.has_menu) + i32::from(plan.has_top) + 1;
        match side {
            Side::Top => [w, 1],
            Side::Tools if plan.is_wide => [plan.tools, h - rows],
            Side::Tools => [w, plan.tools],
            Side::Panel if plan.is_wide => [plan.panel, h - rows],
            Side::Panel => [w, plan.panel],
        }
    }

    /// So many layers, of which some have a mask and some are groups.
    fn some(many: usize) -> Vec<Row> {
        let of = |nth| Row { nth, has_mask: nth % 2 == 1, is_group: nth % 3 == 0 };
        (0..many).rev().map(of).collect()
    }

    #[test]
    fn nothing_lies_on_something_else_and_every_tool_is_there() {
        for w in [20, 40, 60, 80, 94, 104, 120, 190, 260] {
            for h in [4, 12, 18, 24, 28, 30, 36, 42, 60] {
                let plan = Plan::of(w, h, true);
                for (tool, ..) in Tool::ALL {
                    for at in 0..tool.dials().len().max(1) {
                        for lists in [false, true] {
                            let shows = Shows {
                                tools: Some([tool; 2]),
                                dial: at,
                                filter: Some(Filter::Motion),
                                has_wand: at == 0,
                                layers: some(5),
                                first: 1,
                                lists,
                            };
                            check(plan, [w, h], &shows, tool);
                        }
                    }
                }
            }
        }
    }

    fn check(plan: Plan, all: [i32; 2], shows: &Shows, tool: Tool) {
        for side in [Side::Top, Side::Tools, Side::Panel] {
            let size = size(side, plan, all);
            if size[0] <= 0 || size[1] <= 0 {
                continue;
            }
            let laid = Laid::of(side, plan, size, shows);
            for (nth, (area, thing)) in laid.all.iter().enumerate() {
                assert!(area.x >= 0 && area.y >= 0 && area.w > 0, "{all:?} {thing:?}: {area:?}");
                for (other, what) in &laid.all[nth + 1..] {
                    let both = area.intersect(*other);
                    assert!(
                        both.is_empty(),
                        "{all:?} {tool:?}: {thing:?} and {what:?} at {both:?}"
                    );
                }
            }
            let has = |of: &dyn Fn(&Thing) -> bool| laid.all.iter().any(|(_, thing)| of(thing));
            if side == Side::Tools && all[0] >= 60 {
                let tools = laid.all.iter().filter(|(_, thing)| matches!(thing, Thing::Tool(_)));
                assert_eq!(tools.count(), MANY, "{all:?}");
            }
            if side == Side::Panel && all[0] >= 60 {
                if plan.is_wide || shows.lists {
                    assert!(has(&|thing| matches!(thing, Thing::Layer(_))), "{all:?} {tool:?}");
                    assert!(has(&|thing| *thing == Thing::Sign(Act::Remove, Draws::Delete)));
                    continue;
                }
                let dial = tool.dials().get(shows.dial).copied();
                let is_there = |dial: Dial| match dial.is_choice() {
                    true => has(&|thing| *thing == Thing::Small(dial, 0)),
                    false => has(&|thing| *thing == Thing::Dial(dial)),
                };
                assert!(dial.is_none_or(is_there), "{all:?} {tool:?}: {dial:?} can't be seen");
            }
        }
    }

    #[test]
    fn a_wide_window_has_all_beside_the_picture() {
        let plan = Plan::of(150, 42, true);
        assert!(plan.is_wide && plan.has_menu && plan.has_top);
        let shows = Shows { tools: Some([Tool::Light; 2]), layers: some(9), ..Shows::default() };
        let laid = Laid::of(Side::Panel, plan, [plan.panel, 39], &shows);
        let reset = Thing::Button(Act::Reset, "Reset");
        assert!(laid.place(Thing::Lights).is_some() && laid.place(reset).is_some());
        assert!(laid.place(Thing::Dial(Dial::Tune(Knob::Vignette))).is_some());
        let layers = laid.all.iter().filter(|(_, thing)| matches!(thing, Thing::Layer(_)));
        assert!(layers.count() >= 3);
        assert_eq!(Plan::of(150, 42, false).panel, 0);
    }
}
