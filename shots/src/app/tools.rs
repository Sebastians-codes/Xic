//! What one works with: the tools by their names, their keys, and the two ways most of them have. Pure.

use std::ops::Range;

use super::dial::{Bristle, Dial};
use crate::marks::{Mark, What};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Move,
    Select,
    Brush,
    Eraser,
    Clone,
    Fade,
    Arrow,
    Line,
    Box,
    Oval,
    Pen,
    Marker,
    Text,
    Number,
    Blur,
    Spot,
    Zoom,
    Cut,
    Light,
    Looks,
    Filter,
    Frame,
}

/// How many there are, and how they belong together.
pub const MANY: usize = 22;
pub const GROUPS: [Range<usize>; 4] = [0..2, 2..6, 6..17, 17..MANY];

/// What a piece of the picture can be chosen with.
pub const PICKS: [&str; 4] = ["box", "oval", "by hand", "wand"];
pub const WAND: usize = 3;
pub const BY_HAND: usize = 2;

impl Tool {
    /// Each with its name and its key.
    pub const ALL: [(Tool, &str, char); MANY] = [
        (Tool::Move, "move", 'v'),
        (Tool::Select, "select", 'q'),
        (Tool::Brush, "brush", 'h'),
        (Tool::Eraser, "eraser", 'e'),
        (Tool::Clone, "clone", 'j'),
        (Tool::Fade, "gradient", 'd'),
        (Tool::Arrow, "arrow", 'a'),
        (Tool::Line, "line", 'l'),
        (Tool::Box, "box", 'b'),
        (Tool::Oval, "oval", 'o'),
        (Tool::Pen, "pen", 'p'),
        (Tool::Marker, "marker", 'm'),
        (Tool::Text, "text", 't'),
        (Tool::Number, "number", 'n'),
        (Tool::Blur, "hide", 'u'),
        (Tool::Spot, "spot", 's'),
        (Tool::Zoom, "lens", 'z'),
        (Tool::Cut, "crop", 'c'),
        (Tool::Light, "light", 'g'),
        (Tool::Looks, "looks", 'k'),
        (Tool::Filter, "filters", 'x'),
        (Tool::Frame, "frame", 'r'),
    ];

    pub fn by_key(key: char) -> Option<Tool> {
        Tool::ALL.iter().find(|(.., of)| *of == key).map(|(tool, ..)| *tool)
    }

    /// The one that drew a mark.
    pub fn of(mark: &Mark) -> Tool {
        match mark.what {
            What::Arrow(_) => Tool::Arrow,
            What::Line(_) => Tool::Line,
            What::Box(_) => Tool::Box,
            What::Oval(_) => Tool::Oval,
            What::Pen { is_marker: false, .. } => Tool::Pen,
            What::Pen { .. } => Tool::Marker,
            What::Text { .. } => Tool::Text,
            What::Number(..) => Tool::Number,
            What::Blur(_) => Tool::Blur,
            What::Spot(_) => Tool::Spot,
            What::Zoom { .. } => Tool::Zoom,
        }
    }

    pub fn name(self) -> &'static str {
        Tool::ALL[self as usize].1
    }

    pub fn key(self) -> char {
        Tool::ALL[self as usize].2
    }

    /// Whether what it draws is a mark.
    pub fn draws(self) -> bool {
        GROUPS[2].contains(&(self as usize))
    }

    /// Whether it goes over a layer with a brush.
    pub fn paints(self) -> bool {
        matches!(self, Tool::Brush | Tool::Eraser | Tool::Clone)
    }

    /// Whether it makes something of the picture, which one looks at then.
    pub fn looks(self) -> bool {
        matches!(self, Tool::Light | Tool::Looks | Tool::Filter | Tool::Frame)
    }

    /// The usual way it draws, and the other.
    pub fn ways(self) -> Option<[&'static str; 2]> {
        Some(match self {
            Tool::Arrow => ["one tip", "two tips"],
            Tool::Line => ["whole", "dashed"],
            Tool::Box | Tool::Oval => ["outline", "filled"],
            Tool::Text => ["plain", "on a plate"],
            Tool::Number => ["filled", "ring"],
            Tool::Blur => ["soft", "squares"],
            Tool::Spot => ["box", "round"],
            Tool::Zoom => ["2 ×", "4 ×"],
            Tool::Fade => ["to nothing", "to black"],
            _ => return None,
        })
    }

    /// Whether it has a colour and a width to draw with.
    pub fn has_ink(self) -> bool {
        self.has_width() || matches!(self, Tool::Brush | Tool::Fade)
    }

    /// Whether lines so wide are drawn with it, or something else so large.
    pub fn has_width(self) -> bool {
        self.draws() && !matches!(self, Tool::Blur | Tool::Spot)
    }

    /// What its width is the width of.
    pub fn width(self) -> &'static str {
        match self {
            Tool::Text | Tool::Number | Tool::Zoom => "size",
            _ => "width",
        }
    }

    /// What the hand does with it.
    pub fn hint(self) -> &'static str {
        match self {
            Tool::Move => "Drag a layer. Its corners size it, the one above turns it.",
            Tool::Select => "Shift adds to what is chosen, Ctrl takes from it. Del clears it.",
            Tool::Brush => "Paints on a layer of its own, or on the mask that is chosen.",
            Tool::Eraser => "Nothing is lost: what it takes is only hidden.",
            Tool::Clone => "Ctrl and a click says from where. Then paint it elsewhere.",
            Tool::Fade => "Drag from where it is full to where it ends.",
            Tool::Arrow => "Drag from the tail to the tip. Shift keeps it straight.",
            Tool::Line => "Drag from end to end. Shift keeps it straight.",
            Tool::Box => "Drag from corner to corner. Shift makes it a square.",
            Tool::Oval => "Drag from corner to corner. Shift makes it a circle.",
            Tool::Pen => "Draw. With Shift it is a straight line.",
            Tool::Marker => "Draw over what matters. Shift keeps it straight.",
            Tool::Text => "Click where it begins, or on one to change it. Its corners size it.",
            Tool::Number => "Click on what comes first, and then on what is next.",
            Tool::Blur => "Drag over what nobody is to read. It can't be undone in the file.",
            Tool::Spot => "Drag over what is to be seen. The rest gets darker.",
            Tool::Zoom => "Drag from what is small to where it is to be seen large.",
            Tool::Cut => "Drag a new piece, or pull its corners and sides.",
            Tool::Light => "Hold the picture to see it as it was.",
            Tool::Looks => "Each is a beginning: light goes on from there.",
            Tool::Filter => "Each lies over the layers below it, and can be changed.",
            Tool::Frame => "A ground to show the picture on.",
        }
    }

    /// What can be slid with it, from the top.
    pub fn dials(self) -> Vec<Dial> {
        match self {
            Tool::Move => vec![Dial::Large, Dial::Turned],
            Tool::Select => vec![Dial::Alike, Dial::Edge],
            Tool::Brush | Tool::Eraser | Tool::Clone => {
                vec![
                    Dial::Brush(Bristle::Size),
                    Dial::Brush(Bristle::Soft),
                    Dial::Brush(Bristle::Much),
                ]
            }
            Tool::Cut => vec![Dial::Lean, Dial::Size],
            Tool::Light => crate::tune::Knob::ALL.map(|(knob, _)| Dial::Tune(knob)).to_vec(),
            Tool::Looks => vec![Dial::Look],
            Tool::Filter => vec![Dial::Filter],
            Tool::Frame => vec![Dial::Ground, Dial::Margin, Dial::Round, Dial::Shadow],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_tool_has_a_key_of_its_own() {
        for (nth, (tool, name, key)) in Tool::ALL.into_iter().enumerate() {
            assert_eq!((tool as usize, tool.name()), (nth, name));
            assert_eq!(Tool::by_key(key), Some(tool), "{key}");
            // these do something else
            assert!(!"fiyw".contains(key), "{key}");
        }
        assert_eq!(GROUPS.into_iter().flatten().count(), MANY);
    }
}
