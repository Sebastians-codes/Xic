//! What follows the pointer as files are dragged: put together when the drag begins, made
//! beside the window, which goes on meanwhile, and handed over when it is there. A photo without
//! a small picture is a page until that has been made.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

use qxtui::Size;
use qxtui::anim::AnimId;
use qxtui::core::{Cancel, DragLook, DragPicture, PaintDrag, Ui};
use qxtui::terminal::pictures::Colors;

use super::image::Image;
use super::kind::Kind;
use super::letters::Letters;
use super::prints::{self, Colours, Order, Small, Thing};
use super::views::{is_pictured, middle};
use super::{Files, Msg, format};

/// How long nothing shows at the pointer at most: then it is what needs no disk.
const WAIT: Duration = Duration::from_millis(400);
/// The columns a name has room for beside the pointer.
const NAME: i32 = 28;

#[derive(Default)]
pub struct Taken {
    letters: Letters,
    /// The size of a cell the letters were drawn for.
    drawn: Option<Size>,
    /// Counts the drags: what comes late for one is nothing for the next.
    turn: u32,
    running: Option<Running>,
}

struct Running {
    paths: HashSet<PathBuf>,
    job: Cancel,
    wait: AnimId,
    /// What the drag gets if the job takes too long.
    plain: Option<Small>,
    /// What the bottom line says while the pointer is over nothing that takes them.
    said: String,
}

impl Taken {
    /// Whether a drag of this window's own files is under way.
    pub fn is_carrying(&self) -> bool {
        self.running.is_some()
    }

    /// Whether the one that is takes what lies at `path`.
    pub fn holds(&self, path: &Path) -> bool {
        self.running.as_ref().is_some_and(|running| running.paths.contains(path))
    }
}

/// The look of a drag.
pub struct Made {
    pictures: Vec<DragPicture>,
    small: Small,
}

fn shows_pictures(ui: &mut Ui<Files>) -> bool {
    let cell = ui.cell_pixels();
    ui.pictures_can().colors == Colors::Full && cell.w > 0 && cell.h > 0
}

impl Files {
    /// The pointer is on something it could take: has the letters drawn, which takes longest the
    /// first time.
    pub(super) fn expect_drag(&mut self, ui: &mut Ui<Self>) {
        let cell = ui.cell_pixels();
        if !shows_pictures(ui) || self.taken.drawn.replace(cell) == Some(cell) {
            return;
        }
        let letters = self.taken.letters.clone();
        ui.spawn(move |_| {
            for (weight, high) in prints::heights(cell) {
                letters.draw(weight, high);
            }
            Msg::Lettered
        });
    }

    /// What is chosen, for its look: first the entry `at`, which the pointer took hold of, then
    /// those after it.
    fn gather(&self, ui: &Ui<Self>, at: usize, label: &str) -> Order {
        let listing = self.listing();
        let shown = listing.shown.as_ref();
        let around = (at..listing.len()).chain(0..at).filter(|&at| listing.is_selected(at));
        let entries = around.take(prints::MOST).filter_map(|at| shown?.get(at));
        let thing = |entry: crate::read::Entry<'_>| {
            let path = shown.map(|shown| shown.path_of(&entry)).unwrap_or_default();
            let kind = Kind::of(entry.kind, entry.name);
            Thing {
                kind,
                ink: kind.colour(ui.theme()),
                ending: String::from_utf8_lossy(entry.extension()).to_uppercase(),
                known: self.known.get(&path).copied(),
                pictured: is_pictured(&self.settings, &entry),
                photos: self
                    .peeks
                    .held
                    .get(&path)
                    .map(|held| held.photos.clone())
                    .unwrap_or_default(),
                path,
            }
        };
        Order {
            things: entries.map(thing).collect(),
            label: [middle(label, NAME), "1 item".to_owned()],
            cell: ui.cell_pixels(),
            colours: Colours::of(ui.theme()),
        }
    }

    /// The drag of `paths` has begun: makes its look.
    pub(super) fn dress_drag(
        &mut self,
        ui: &mut Ui<Self>,
        at: usize,
        label: &str,
        paths: HashSet<PathBuf>,
    ) {
        self.undress_drag(ui);
        let count = paths.len();
        let order = self.gather(ui, at, label);
        let bytes = self.listing().taken_bytes();
        let mut said = format!("{count} item{} taken", if count == 1 { "" } else { "s" });
        if bytes > 0 {
            said += &format!(" · {}", format::size(bytes));
        }
        self.says = Some(said.clone());
        self.taken.turn += 1;
        let turn = self.taken.turn;
        let (sharp, coloured) = (shows_pictures(ui), ui.pictures_can().colors != Colors::None);
        let plain = Some(Small::new(&order, &[]));
        let (thumbs, types) = (self.thumbs.clone(), self.types.clone());
        let (letters, sender) = (self.taken.letters.clone(), ui.sender());
        let job = ui.spawn(move |cancel| {
            let show = |photos: &[Option<Image>]| {
                let pictures = match sharp {
                    true => order.pictures(photos, &letters, cancel),
                    false => Vec::new(),
                };
                let small = Small::new(&order, photos);
                sender.post(Msg::Dressed(turn, Some(Made { pictures, small })));
            };
            let mut photos = if coloured { order.photos(&thumbs, cancel) } else { Vec::new() };
            show(&photos);
            if coloured {
                order.make_photos(&mut photos, (&thumbs, &types), cancel, show);
            }
            Msg::Dressed(turn, None)
        });
        let wait = ui.after(WAIT, move || Msg::Dressed(turn, None));
        self.taken.running = Some(Running { paths, job, wait, plain, said });
    }

    /// A look of the drag `turn` is there, in place of the one before; without one, it has to do
    /// with what it has, or with the plain one.
    pub(super) fn dressed(&mut self, ui: &mut Ui<Self>, turn: u32, made: Option<Made>) {
        let running = self.taken.running.as_mut().filter(|_| turn == self.taken.turn);
        let Some(running) = running else { return };
        let made = match made {
            Some(made) => {
                ui.cancel(running.wait);
                running.plain = None;
                Some(made)
            }
            None => running.plain.take().map(|small| Made { pictures: Vec::new(), small }),
        };
        if let Some(Made { pictures, small }) = made {
            let cells: PaintDrag = Box::new(move |drag, canvas| small.paint(drag, canvas));
            ui.set_drag_look(DragLook { cells: Some(cells), pictures, coming: false });
        }
    }

    /// The drag has ended.
    pub(super) fn undress_drag(&mut self, ui: &mut Ui<Self>) {
        if let Some(running) = self.taken.running.take() {
            running.job.cancel();
            ui.cancel(running.wait);
            if !self.cut {
                self.peeks.plain.retain(|look, _| !look.pale);
            }
        }
    }

    /// What is taken, for the bottom line.
    pub(super) fn taken_said(&self) -> Option<String> {
        self.taken.running.as_ref().map(|running| running.said.clone())
    }
}

#[cfg(test)]
mod tests;
