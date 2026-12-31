//! Which dot of the graph is rested on, by the pointer or the keys, and telling the app once it
//! has been for a moment.

use std::time::Duration;

use qxtui::Rect;
use qxtui::anim::AnimId;
use qxtui::core::{App, Cx};

use super::{Cut, Look, UsageEvent, UsageView, share_text, size_text};

pub(super) const DUE: u32 = 3;
const DELAY: Duration = Duration::from_millis(400);
/// The most of a folder's pieces that are named.
const NAMED: usize = 6;

/// What a card says of the dot rested on.
#[derive(Clone, Debug, PartialEq)]
pub struct Rested {
    /// The keys to it from the root.
    pub keys: Vec<u64>,
    /// The cells of the screen its dot covers.
    pub at: Rect,
    /// The frame of the dot's name, which the card never covers, and the line that tells about
    /// it, which it leaves seen where there is room.
    pub clear: [Rect; 2],
    pub name: String,
    pub folder: bool,
    pub size: String,
    /// Its part of the folder in the middle.
    pub share: String,
    /// A folder's largest pieces, with their sizes, and how many more there are.
    pub inside: Vec<(String, String)>,
    pub more: u64,
}

/// What was used last, and so says which dot counts as rested on.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum By {
    #[default]
    Nothing,
    Pointer,
    Keys,
}

#[derive(Default)]
pub(super) struct Rest {
    pub by: By,
    /// What the wait is for, or what was told of.
    on: Option<Vec<u64>>,
    timer: Option<AnimId>,
    told: Option<Rested>,
}

impl UsageView {
    /// The way from the middle to the piece that counts as rested on.
    fn rest_path<A: App>(&self, cx: &mut Cx<'_, A, UsageEvent>) -> Option<Vec<u32>> {
        if self.look != Look::Graph || self.held.is_some() || self.graph.is_pressed() {
            return None;
        }
        let path = match self.rest.by {
            By::Nothing => return None,
            By::Pointer => self.pointed.clone()?,
            By::Keys if cx.ui.focused() == Some(cx.ui.me()) => self.chosen.clone()?,
            By::Keys => return None,
        };
        // the smaller ones together are no one thing
        let one = path.is_empty() || self.middle.get(&path).is_some_and(|piece| piece.smaller == 0);
        one.then_some(path)
    }

    /// The cells of the screen the dot of `path` covers; none before the graph is laid out,
    /// which a paint does.
    fn rest_at<A: App>(&self, cx: &mut Cx<'_, A, UsageEvent>, path: &[u32]) -> Option<Rect> {
        let dot = if path.is_empty() { 0 } else { self.graph.dot_of(path)? };
        let (view, chart) = (cx.ui.rect(), self.places.chart);
        let cells = self.graph.cells(dot)?;
        let cells = cells.intersect(Rect::new(0, 0, chart.w, chart.h));
        let at =
            Rect::new(view.x + chart.x + cells.x, view.y + chart.y + cells.y, cells.w, cells.h);
        (!cells.is_empty()).then_some(at)
    }

    fn rest_clear<A: App>(&self, cx: &mut Cx<'_, A, UsageEvent>, path: &[u32]) -> [Rect; 2] {
        let (view, chart) = (cx.ui.rect(), self.places.chart);
        let dot = if path.is_empty() { Some(0) } else { self.graph.dot_of(path) };
        let name =
            dot.and_then(|dot| self.graph.frame_cells(dot)).map_or(Rect::default(), |name| {
                Rect::new(view.x + chart.x + name.x, view.y + chart.y + name.y, name.w, name.h)
            });
        [name, Rect::new(view.x + 2, view.bottom() - 1, view.w - 4, 1)]
    }

    fn rested(&self, path: &[u32], at: Rect, clear: [Rect; 2]) -> Option<Rested> {
        let piece = if path.is_empty() { &self.middle } else { self.middle.get(path)? };
        let keys = self.keys(path);
        let share = share_text(piece.size as f64 / self.middle.size.max(1) as f64);
        let (mut inside, mut more) = (Vec::new(), 0);
        if piece.folder || path.is_empty() {
            // the middle's pieces are cut only so deep
            let fetched = (self.source)(&keys, Cut::Rings);
            let mut below: Vec<_> = fetched.as_ref().unwrap_or(piece).below.iter().collect();
            below.sort_by_key(|piece| std::cmp::Reverse(piece.size));
            for piece in below {
                if piece.smaller == 0 && inside.len() < NAMED {
                    let slash = if piece.folder { "/" } else { "" };
                    inside.push((format!("{}{slash}", piece.name), size_text(piece.size)));
                } else {
                    more += u64::from(piece.smaller.max(1));
                }
            }
        }
        Some(Rested {
            keys,
            at,
            clear,
            name: piece.name.clone(),
            folder: piece.folder || path.is_empty(),
            size: size_text(piece.size),
            share,
            inside,
            more,
        })
    }

    /// Looks at what is rested on now: another one is waited for anew, and the one told of is
    /// told again where it moved or grew.
    pub(super) fn watch_rest<A: App>(&mut self, cx: &mut Cx<'_, A, UsageEvent>) {
        let Some(path) = self.rest_path(cx) else { return self.drop_rest(cx) };
        let keys = self.keys(&path);
        if self.rest.on.as_ref() != Some(&keys) {
            self.drop_rest(cx);
            self.rest.on = Some(keys);
            self.rest.timer = Some(cx.ui.after(DUE, DELAY));
            return;
        }
        if self.rest.told.is_none() {
            return;
        }
        let Some(at) = self.rest_at(cx, &path) else { return };
        let clear = self.rest_clear(cx, &path);
        let Some(told) = &self.rest.told else { return };
        let piece = if path.is_empty() { Some(&self.middle) } else { self.middle.get(&path) };
        if told.at != at
            || told.clear != clear
            || piece.map(|piece| size_text(piece.size)).as_ref() != Some(&told.size)
        {
            self.tell_rest(cx, &path, at);
        }
    }

    pub(super) fn rest_due<A: App>(&mut self, cx: &mut Cx<'_, A, UsageEvent>) {
        self.rest.timer = None;
        let Some(path) = self.rest_path(cx) else { return self.drop_rest(cx) };
        if self.rest.on.as_ref() != Some(&self.keys(&path)) {
            return;
        }
        match self.rest_at(cx, &path) {
            Some(at) => self.tell_rest(cx, &path, at),
            // off the chart while the camera is on its way, and a graph then at rest is not
            // looked over again
            None => self.rest.timer = Some(cx.ui.after(DUE, DELAY)),
        }
    }

    fn tell_rest<A: App>(&mut self, cx: &mut Cx<'_, A, UsageEvent>, path: &[u32], at: Rect) {
        let clear = self.rest_clear(cx, path);
        self.rest.told = self.rested(path, at, clear);
        if let Some(told) = &self.rest.told {
            cx.ui.emit(UsageEvent::Rested(Some(Box::new(told.clone()))));
        }
    }

    /// Takes the card away until the pointer or the keys rest on a dot again.
    pub fn let_go<A: App>(&mut self, cx: &mut Cx<'_, A, UsageEvent>) {
        self.rest.by = By::Nothing;
        self.drop_rest(cx);
    }

    pub(super) fn drop_rest<A: App>(&mut self, cx: &mut Cx<'_, A, UsageEvent>) {
        if let Some(timer) = self.rest.timer.take() {
            cx.ui.cancel(timer);
        }
        self.rest.on = None;
        if self.rest.told.take().is_some() {
            cx.ui.emit(UsageEvent::Rested(None));
        }
    }
}
