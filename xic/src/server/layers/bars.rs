//! The surface on which the shell draws what is on windows' titlebars. It is
//! never shown itself: each bar has its pieces from it.

use layout::Rect;
use wire::proto::xic_shell_v1::{error, titlebar_part};

use super::LayerSurface;
use crate::render::scene::{Element, Mark, Piece};
use crate::server::{Cx, Fault, Server, WindowRef};

/// More than there are windows.
const MOST_PIECES: usize = 1024;
/// A piece ends at most this far from the surface's corner.
const FARTHEST: i32 = 1 << 16;

/// What a piece is of: a window by its number, or any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    Title(u32),
    Mark(Mark),
}

/// Which pieces a surface has, and where on it they are.
#[derive(Debug, Default)]
pub struct Sheet {
    /// Since the last commit; the next one makes them those there are.
    coming: Option<Vec<(Part, Rect)>>,
    now: Vec<(Part, Rect)>,
}

impl Sheet {
    pub(super) fn committed(&mut self) {
        if let Some(coming) = self.coming.take() {
            self.now = coming;
        }
    }

    fn find(&self, part: Part) -> Option<Rect> {
        let found = self.now.iter().find(|p| p.0 == part);
        found.map(|p| p.1)
    }
}

fn part(what: u32, window: u32) -> Option<Part> {
    Some(match what {
        titlebar_part::TITLE => Part::Title(window),
        titlebar_part::MINIMIZE => Part::Mark(Mark::Minimize),
        titlebar_part::MAXIMIZE => Part::Mark(Mark::Maximize),
        titlebar_part::RESTORE => Part::Mark(Mark::Restore),
        titlebar_part::CLOSE => Part::Mark(Mark::Close),
        _ => return None,
    })
}

/// Whether a piece is somewhere on a surface, however large that is.
fn sound([x, y, w, h]: [i32; 4]) -> bool {
    let along =
        |from: i32, long: i32| (0..FARTHEST).contains(&from) && long > 0 && long <= FARTHEST - from;
    along(x, w) && along(y, h)
}

impl Cx<'_> {
    fn sheet_layer(&mut self, object: u32, wl_surface: u32) -> Result<&mut LayerSurface, Fault> {
        let surface = self.resources.surface(wl_surface);
        let layer = surface.and_then(|s| self.resources.layer_of(s));
        layer.ok_or_else(|| {
            let code = error::NOT_A_LAYER;
            Fault::protocol(object, code, "not a layer surface")
        })
    }

    /// Has the layer surface of `wl_surface` hold what is on the titlebars,
    /// and begins the list of what is where on it.
    pub fn draw_bars_on(&mut self, object: u32, wl_surface: u32) -> Result<(), Fault> {
        let sheet = &mut self.sheet_layer(object, wl_surface)?.bars;
        let new = sheet.is_none();
        sheet.get_or_insert_default().coming = Some(Vec::new());
        self.shared.layers.dirty |= new;
        Ok(())
    }

    /// Adds to that list.
    pub fn add_bar_piece(
        &mut self,
        object: u32,
        wl_surface: u32,
        (what, window): (u32, u32),
        at: [i32; 4],
    ) -> Result<(), Fault> {
        let layer = self.sheet_layer(object, wl_surface)?;
        let coming = layer.bars.as_mut().and_then(|s| s.coming.as_mut());
        let found = coming.zip(part(what, window).filter(|_| sound(at)));
        let Some((list, part)) = found else {
            let code = error::INVALID_PIECE;
            return Err(Fault::protocol(object, code, "no such piece"));
        };
        if list.len() >= MOST_PIECES {
            return Err(Fault::implementation(object, "too many pieces"));
        }
        let [x, y, w, h] = at;
        list.push((part, Rect::new(x, y, w, h)));
        Ok(())
    }
}

impl Server {
    /// Appends what the shell has drawn of a titlebar, its corner that of
    /// all: from the surface made for the monitor of registry name `output`,
    /// or else from another's.
    pub(super) fn compose_piece(&self, piece: Piece, output: u32, out: &mut Vec<Element>) {
        let part = match piece {
            Piece::Mark(mark) => Part::Mark(mark),
            Piece::Title(window) => match self.told_number(window) {
                Some(number) => Part::Title(number),
                None => return,
            },
        };
        let mut found = None;
        for item in self.shared.layers.bars() {
            let Some(client) = self.client(item.key.client) else {
                continue;
            };
            let mut layers = client.resources.layers.iter();
            let layer = layers.find(|l| l.object == item.key.object);
            let sheet = layer.and_then(|l| l.bars.as_ref());
            if let Some(at) = sheet.and_then(|s| s.find(part)) {
                found = Some((item.key, client, at));
                if item.key.output == output {
                    break;
                }
            }
        }
        let Some((key, client, at)) = found else {
            return;
        };
        let from = out.len();
        let origin = (-at.loc.x, -at.loc.y);
        self.compose_tree(key.client, client, key.surface, origin, out);
        for element in &mut out[from..] {
            element.clip = Some(Rect::new(0, 0, at.size.w, at.size.h));
        }
    }

    /// The number the shell knows a client's window by.
    fn told_number(&self, window: WindowRef) -> Option<u32> {
        let mut told = self.shared.ipc.told_windows();
        told.find(|w| w.client == Some(window)).map(|w| w.number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_piece_lies_on_the_surface() {
        assert!(sound([0, 0, 1, 1]));
        assert!(sound([FARTHEST - 1, 32, 1, 32]));
        for at in [
            [-1, 0, 10, 10],
            [0, i32::MIN, 10, 10],
            [0, 0, 0, 10],
            [0, 0, 10, -1],
            [FARTHEST - 1, 0, 2, 1],
            [i32::MAX, 0, i32::MAX, 1],
        ] {
            assert!(!sound(at), "{at:?}");
        }
    }

    #[test]
    fn a_list_is_what_there_is_once_it_is_committed() {
        let mut sheet = Sheet::default();
        let (title, at) = (Part::Title(3), Rect::new(0, 32, 200, 32));
        sheet.coming = Some(vec![(title, at)]);
        assert_eq!(sheet.find(title), None);
        sheet.committed();
        assert_eq!(sheet.find(title), Some(at));
        assert_eq!(sheet.find(Part::Title(4)), None);
        // One that names none anew leaves it.
        sheet.committed();
        assert_eq!(sheet.find(title), Some(at));
        sheet.coming = Some(Vec::new());
        sheet.committed();
        assert_eq!(sheet.find(title), None);
    }

    #[test]
    fn parts_are_the_protocols() {
        assert_eq!(part(titlebar_part::TITLE, 7), Some(Part::Title(7)));
        assert_eq!(part(titlebar_part::CLOSE, 7), Some(Part::Mark(Mark::Close)));
        assert_eq!(part(9, 7), None);
    }
}
