//! The menus: above the picture all that can be done, and by a right click what can be done there.

use qxtui::Point;
use qxtui::core::{ContextMenu, MenuItem, Ui};
use qxtui::widgets::{Menu, MenuBar};

use super::dial::Dial;
use super::edits::New;
use super::tools::Tool;
use super::{Act, Msg, Shots};
use crate::filter::FILTERS;
use crate::layers::{Kind, Layer, capital};
use crate::mix::{BLENDS, Blend};
use crate::shape::Turn;
use crate::stand::GROUNDS;
use crate::tune::LOOKS;

type Item = MenuItem<Msg>;

fn item(label: &str, act: Act) -> Item {
    MenuItem::new(label, Msg::Act(act))
}

fn by(label: &str, keys: &str, act: Act) -> Item {
    Item { hint: Some(keys.into()), ..item(label, act) }
}

fn when(is_there: bool, item: Item) -> Item {
    Item { enabled: is_there, ..item }
}

/// One of several, of which one is chosen.
fn one_of(is_on: bool, name: &str, act: Act) -> Item {
    item(&format!("{} {}", if is_on { "●" } else { " " }, capital(name)), act)
}

fn news() -> Vec<Item> {
    vec![
        item("Paint", Act::Add(New::Paint)),
        item("Light", Act::Add(New::Light)),
        item("Curves", Act::Add(New::Curves)),
        item("Colour", Act::Add(New::Colour)),
        item("Gradient", Act::Take(Tool::Fade)),
        MenuItem::sub("Filter", filters()),
        item("Group with nothing in it", Act::Add(New::Group)),
        MenuItem::separator(),
        item("Picture from a file…", Act::Ask),
        by("Picture from the clipboard", "Ctrl+V", Act::Paste),
    ]
}

fn filters() -> Vec<Item> {
    let one =
        |&(filter, name, _): &(_, &str, _)| item(&capital(name), Act::Add(New::Filter(filter)));
    FILTERS.iter().map(one).collect()
}

fn blends(app: &Shots) -> Vec<Item> {
    let now = app.layer().blend;
    BLENDS.iter().map(|(blend, name)| one_of(*blend == now, name, Act::Over(*blend))).collect()
}

/// The layers into which what is chosen can go.
fn others(app: &Shots) -> Vec<Item> {
    let (now, active) = (&app.history.now, app.active());
    let can = |(nth, layer): &(usize, &Layer)| {
        let is_one = !layer.is_change() && !layer.hides() && !layer.is_group();
        *nth != active && is_one && now.is_seen(*nth)
    };
    let one = |(_, layer): (usize, &Layer)| item(&layer.name(), Act::CarryTo(layer.id));
    let mut items = vec![by("A new layer", "Ctrl+Shift+J", Act::Carve(true))];
    items.extend(now.layers.iter().enumerate().rev().filter(can).map(one));
    items
}

/// What can be done with a mask, and with a layer.
fn masks(app: &Shots) -> Vec<Item> {
    let (has_pick, layer) = (app.history.now.pick.is_some(), app.layer());
    let has = layer.mask.is_some();
    let is_on = layer.mask.as_ref().is_none_or(|mask| mask.is_on);
    vec![
        item(if has_pick { "Of what is chosen" } else { "Add, or paint on it" }, Act::Mask),
        when(has, item("The other way round", Act::MaskTurn)),
        when(has, item(if is_on { "Leave it out" } else { "Have it count again" }, Act::MaskOn)),
        when(has, item("Choose what it shows", Act::PickMask)),
        when(has, item("Remove", Act::Unmask)),
    ]
}

/// What can be done with groups.
fn groups(app: &Shots) -> Vec<Item> {
    let (layer, now) = (app.layer(), &app.history.now);
    let is_plain = layer.blend == Blend::Normal;
    let has_many = app.marked().len() > 1;
    let name = if has_many { "Group those that are marked" } else { "Group it" };
    let mut items = vec![when(app.no_group().is_none(), by(name, "Ctrl+G", Act::Group))];
    if layer.is_group() {
        let apart = one_of(layer.is_apart(), "changes only what is in it", Act::Apart);
        items.push(by("Ungroup", "Ctrl+Shift+G", Act::Ungroup));
        items.push(when(is_plain, apart));
    } else {
        let is_in = now.group_of(app.active()).is_some();
        items.push(when(is_in, by("Take it out of its group", "Ctrl+Shift+G", Act::Ungroup)));
    }
    items
}

fn layer(app: &Shots) -> Vec<Item> {
    let (layer, nth) = (app.layer(), app.active());
    let is_photo = layer.kind == Kind::Photo;
    let goes = |up| app.history.now.step(nth, up, |id| app.is_shut(id)).is_some();
    let merge = if layer.is_group() { "Merge all that is in it" } else { "Merge down" };
    let can_merge = nth > 0 || layer.is_group();
    let can_bake = !layer.is_change() && !layer.hides() && !layer.is_group() && !is_photo;
    let mut items = vec![
        MenuItem::sub("New", news()),
        by("Copy of it", "Ctrl+J", Act::Double),
        by("Rename…", "F2", Act::Rename),
        when(!is_photo, by("Delete", "Del", Act::Drop)),
        MenuItem::separator(),
        MenuItem::sub("Mask", masks(app)),
        MenuItem::sub("Lies over the rest as", blends(app)),
        item(if layer.is_seen { "Hide" } else { "Show" }, Act::Eye(nth)),
        MenuItem::separator(),
    ];
    items.extend(groups(app));
    items.extend([
        MenuItem::separator(),
        when(goes(true), by("Up", "]", Act::Order(true))),
        when(goes(false), by("Down", "[", Act::Order(false))),
        MenuItem::separator(),
        when(can_merge, by(merge, "Ctrl+E", Act::Merge)),
        when(can_bake, item("Make a picture of it", Act::Bake)),
        by("Merge all that is seen", "Ctrl+Shift+E", Act::MergeAll),
    ]);
    items
}

fn select(app: &Shots) -> Vec<Item> {
    let has = app.history.now.pick.is_some();
    let way =
        |nth, name: &str| one_of(app.tool == Tool::Select && app.by == nth, name, Act::By(nth));
    vec![
        way(0, "a box"),
        way(1, "an oval"),
        way(2, "by hand"),
        way(3, "the wand: what is alike"),
        MenuItem::separator(),
        by("All", "Ctrl+A", Act::PickAll),
        when(has, by("Nothing", "Ctrl+Shift+A", Act::PickNone)),
        by("The other way round", "Ctrl+I", Act::PickTurn),
        when(app.layer().mask.is_some(), item("What the mask shows", Act::PickMask)),
        MenuItem::separator(),
        when(has, by("Copy to a new layer", "Ctrl+J", Act::Carve(false))),
        when(has, MenuItem::sub("Move it to", others(app))),
        when(has, item("Make a mask of it", Act::Mask)),
        when(has, by("Delete what is in it", "Del", Act::Clear)),
        when(has, item("Crop to it", Act::CropPick)),
    ]
}

fn edit(app: &Shots) -> Vec<Item> {
    vec![
        when(app.history.can_go_back(), by("Undo", "Ctrl+Z", Act::Back)),
        when(app.history.can_go_again(), by("Redo", "Ctrl+Y", Act::Again)),
        MenuItem::separator(),
        by("Paste a picture", "Ctrl+V", Act::Paste),
        by("Copy of the layer", "Ctrl+J", Act::Double),
        by("Delete", "Del", Act::Remove),
        MenuItem::separator(),
        when(app.subject().has_ink(), by("Take a colour from the picture", "I", Act::Pick)),
        when(app.subject().has_ink(), by("A colour by its code…", "#", Act::Code)),
        MenuItem::separator(),
        item("Fit the layer to the picture", Act::Fit),
        item("Mirror the layer", Act::Flip(true)),
        item("Flip the layer", Act::Flip(false)),
        one_of(app.pulls(), "its corners pull it into shape", Act::Pull),
        when(app.is_pulled(), item("Have its corners where they were", Act::Unpull)),
    ]
}

fn picture(app: &Shots) -> Vec<Item> {
    let ground = app.slid(Dial::Ground);
    let grounds = GROUNDS.iter().enumerate().map(|(nth, (name, _))| {
        one_of(ground == nth as i16, name, Act::Slide(Dial::Ground, nth as i16))
    });
    vec![
        item("Lay a file on it…", Act::Ask),
        MenuItem::separator(),
        match app.work {
            Some(_) => by("Save its layers", "Ctrl+S", Act::Save),
            None => by("Save beside it", "Ctrl+S", Act::Save),
        },
        by("As what, and how good…", "Ctrl+Shift+S", Act::Take(Tool::Save)),
        item("Save as…", Act::Where),
        when(app.work.is_none(), item("Save with its layers", Act::Layers)),
        when(app.work.is_some(), item("Save as a picture", Act::Export)),
        by("Copy", "Ctrl+C", Act::Copy),
        by("Copy and close", "Enter", Act::Done),
        MenuItem::separator(),
        by("Crop", "C", Act::Take(Tool::Cut)),
        item("Turn left", Act::Turn(Turn::Left)),
        item("Turn right", Act::Turn(Turn::Right)),
        item("Mirror", Act::Turn(Turn::Mirror)),
        item("Flip", Act::Turn(Turn::Flip)),
        MenuItem::sub("Frame", grounds.collect()),
        MenuItem::separator(),
        by("Close", "Ctrl+Q", Act::Close),
    ]
}

fn filter(app: &Shots) -> Vec<Item> {
    let look = app.slid(Dial::Look);
    let looks = LOOKS.iter().enumerate().map(|(nth, (name, _))| {
        one_of(look == nth as i16, name, Act::Slide(Dial::Look, nth as i16))
    });
    let mut items = vec![
        by("Light and colours", "G", Act::Take(Tool::Light)),
        by("Curves", "Shift+G", Act::Take(Tool::Curves)),
        MenuItem::sub("Look", looks.collect()),
        item("What does it good", Act::Auto),
        item("From black to white", Act::Stretch(false)),
        item("Each colour from black to white", Act::Stretch(true)),
        MenuItem::separator(),
    ];
    items.extend(filters());
    items
}

fn view(app: &Shots) -> Vec<Item> {
    vec![
        by("Nearer", "Ctrl++", Act::Nearer(true)),
        when(!app.is_whole, by("Further", "Ctrl+-", Act::Nearer(false))),
        when(!app.is_whole, by("All of it", "0", Act::Whole)),
        when(app.view.scale != 1.0, item("Pixel for pixel", Act::Real)),
        MenuItem::separator(),
        by(if app.looks_back { "As it is" } else { "As it was" }, "Y", Act::LookBack),
        by(if app.has_panel { "Without the panel" } else { "With the panel" }, "Tab", Act::Panel),
    ]
}

pub fn bar() -> MenuBar<Shots> {
    MenuBar::new([
        Menu::new("Picture", picture),
        Menu::new("Edit", edit),
        Menu::new("Layer", layer),
        Menu::new("Select", select),
        Menu::new("Filter", filter),
        Menu::new("View", view),
    ])
}

/// All that any of them can do right now.
#[cfg(test)]
pub fn all(app: &Shots) -> Vec<(String, Act)> {
    fn flat(items: Vec<Item>, all: &mut Vec<(String, Act)>) {
        for item in items.into_iter().filter(|item| item.enabled) {
            if let Some(Msg::Act(act)) = item.msg {
                all.push((item.label, act));
            }
            flat(item.submenu.unwrap_or_default(), all);
        }
    }
    let mut all = Vec::new();
    for of in [picture, edit, layer, select, filter, view] {
        flat(of(app), &mut all);
    }
    all
}

/// What a click on something opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    New,
    Blend,
    Layer,
    Pick,
}

pub fn open(ui: &mut Ui<Shots>, app: &Shots, of: Of, at: Point) {
    let items = match of {
        Of::New => news(),
        Of::Blend => blends(app),
        Of::Layer => layer(app),
        Of::Pick => select(app).split_off(5),
    };
    ui.open(ContextMenu::new(items, at));
}
