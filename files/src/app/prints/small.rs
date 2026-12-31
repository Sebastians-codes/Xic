//! The same where the terminal shows no pictures at the pointer: the prints in half cells, and
//! the words on the line above it.

use std::sync::Arc;

use qxtui::core::Drag;
use qxtui::core::canvas::Canvas;
use qxtui::render::{Cell, TextStyle, width};
use qxtui::{Color, Point, Rect, Size};

use super::super::folder_art::{self, Pose};
use super::super::image::Image;
use super::super::kind::Kind;
use super::{Mark, Order};
use crate::desktop::places::PlaceKind;
use crate::preview::cut;

/// How far the prints behind the first one reach out from under it.
const BEHIND: [i32; super::MOST] = [0, 2, 5];

/// Columns and rows of a print, and over a target with more to say.
const ROWS: [i32; 2] = [3, 2];
const LYING: [i32; 2] = [8, 6];
const STANDING: [i32; 2] = [5, 4];
const FOLDER: [i32; 2] = [7, 5];

struct Print {
    kind: Kind,
    ink: Color,
    ending: String,
    known: Option<PlaceKind>,
    inside: Arc<[Image]>,
    /// Its photo in both sizes, a pixel for each half of a cell.
    photo: Option<[Image; 2]>,
}

pub struct Small {
    prints: Vec<Print>,
    label: String,
}

impl Small {
    /// Of these things, with those photos of them that are there.
    pub fn new(order: &Order, photos: &[Option<Image>]) -> Self {
        let photo = |photo: &Image| {
            let columns = if photo.w >= photo.h { LYING } else { STANDING };
            [0, 1].map(|less| {
                let to = Size::new(columns[less], ROWS[less] * 2);
                let rgba = cut::middle(&photo.rgba, Size::new(photo.w as i32, photo.h as i32), to);
                Image { w: to.w as usize, h: to.h as usize, rgba }
            })
        };
        let prints = order.things.iter().enumerate().map(|(at, thing)| Print {
            kind: thing.kind,
            ink: thing.ink,
            ending: thing.ending.clone(),
            known: thing.known,
            inside: thing.photos.clone(),
            photo: photos.get(at).and_then(Option::as_ref).map(photo),
        });
        Self { prints: prints.collect(), label: order.label[0].clone() }
    }

    /// Paints it around the pointer, and says where.
    pub fn paint(&self, drag: &Drag, canvas: &mut Canvas<'_>) -> Vec<Rect> {
        self.lay(drag.at(), Mark::of(drag.answer()), drag.makes_way, canvas)
    }

    fn lay(
        &self,
        at: Point,
        mark: Option<Mark>,
        makes_way: bool,
        canvas: &mut Canvas<'_>,
    ) -> Vec<Rect> {
        let theme = canvas.theme();
        let less = usize::from(makes_way);
        let first = self.prints.first().map_or(0, |print| print.columns(less));
        let sign = if mark.is_some() { 3 } else { 0 };
        let said = sign + width::of_text(&self.label) + 2;
        let reach = first + BEHIND[self.prints.len().clamp(1, super::MOST) - 1];
        // beside the pointer, but not over the window's edge
        let x = (at.x + 1).min(canvas.width() - said.max(reach)).max(0);
        // the line above the pointer: its own holds the name of what is under it
        let line = if at.y > 0 { at.y - 1 } else { 1 };

        let mut areas = Vec::new();
        for (print, behind) in self.prints.iter().zip(BEHIND).rev() {
            let columns = print.columns(less);
            let left = (first + behind - columns).max(0);
            let top = line - ROWS[less] - i32::from(behind > 0);
            let area = Rect::new(x + left, top, columns, ROWS[less]);
            print.paint(canvas, area, less);
            areas.push(area);
        }
        if mark == Some(Mark::Not) {
            for area in &areas {
                pale(canvas, *area);
            }
        }

        let ground = theme.overlay_ground().mix(theme.title, 0.1);
        let line = Rect::new(x, line, said, 1);
        canvas.fill_rect(line, ground);
        if let Some(mark) = mark {
            let bg = mark.ground(theme);
            let style = TextStyle { fg: canvas.ink_on(bg), bg, bold: true };
            canvas.text(x, line.y, mark.letter(), style);
        }
        let style = TextStyle { fg: theme.title, bg: ground, bold: false };
        canvas.text(x + sign + 1, line.y, &self.label, style);
        areas.push(line);
        areas
    }
}

impl Print {
    fn columns(&self, less: usize) -> i32 {
        match &self.photo {
            Some(photo) => photo[less].w as i32,
            None if self.kind == Kind::Folder => FOLDER[less],
            None => STANDING[less],
        }
    }

    fn paint(&self, canvas: &mut Canvas<'_>, area: Rect, less: usize) {
        let theme = canvas.theme();
        if let Some(photo) = &self.photo {
            return photograph(canvas, area, &photo[less]);
        }
        if self.kind == Kind::Folder {
            // too low for photos and a front before them
            let inside = if area.h > 2 { &self.inside[..] } else { &[] };
            // drawn a column wider it fills the area
            let wide = Rect::new(area.x, area.y, area.w + 1, area.h);
            let ground = theme.overlay_ground();
            let mut canvas = canvas.clipped(area);
            let top = area.x..area.right();
            let behind: Vec<_> =
                top.clone().map(|x| canvas.cell(x, area.y).map(|cell| *cell)).collect();
            let pose = (Pose::REST, false);
            folder_art::blocks(&mut canvas, wide, self.known, inside, pose, ground);
            // beside its tab shows what lies behind it
            for (x, behind) in top.zip(behind) {
                let cell = canvas.cell(x, area.y).filter(|cell| cell.bg == ground);
                if let (Some(cell), Some(behind)) = (cell, behind) {
                    cell.bg = if behind.ch() == '▀' { behind.fg } else { behind.bg };
                }
            }
            return;
        }
        let ground = theme.faint;
        canvas.fill_rect(area, ground);
        let style = TextStyle { fg: self.ink, bg: ground, bold: true };
        canvas.text(area.x + area.w / 2, area.y, self.kind.letter(), style);
        if width::of_text(&self.ending) <= area.w {
            canvas.text_within(area.x, area.y + 1, area.w, &self.ending, style);
        }
    }
}

/// Two pixels a cell, one above the other.
fn photograph(canvas: &mut Canvas<'_>, area: Rect, photo: &Image) {
    let pixels = photo.rgba.as_chunks::<4>().0;
    let colour = |x: usize, y: usize| {
        let [r, g, b, _] = pixels[y * photo.w + x];
        Color::rgb(r, g, b)
    };
    for y in 0..area.h as usize {
        for x in 0..area.w as usize {
            if let Some(cell) = canvas.cell(area.x + x as i32, area.y + y as i32) {
                *cell = Cell::new('▀', colour(x, y * 2), colour(x, y * 2 + 1));
            }
        }
    }
}

/// It can't be put here.
fn pale(canvas: &mut Canvas<'_>, area: Rect) {
    let ground = canvas.theme().overlay_ground();
    for (x, y) in (area.y..area.bottom()).flat_map(|y| (area.x..area.right()).map(move |x| (x, y)))
    {
        if let Some(cell) = canvas.cell(x, y) {
            (cell.fg, cell.bg) = (cell.fg.mix(ground, 0.5), cell.bg.mix(ground, 0.5));
        }
    }
}
