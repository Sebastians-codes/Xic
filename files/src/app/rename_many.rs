//! Renaming several files at once, each new name shown beside the old before anything is done.

use std::path::PathBuf;

use qxtui::Rect;
use qxtui::core::canvas::{Canvas, Sign};
use qxtui::core::{Flags, Id, Styled, Ui, View, Widget, WidgetId};
use qxtui::render::TextStyle;
use qxtui::terminal::{Key, KeyEvent};
use qxtui::widgets::{Container, Label, Modal, ModalEvent, TextEvent, TextField};

use super::jobs::shown;
use super::paint::sign;
use super::{Files, Msg};
use crate::ops::{self, Case, Op, Problem, Rule, plan_rename};

pub struct RenameMany {
    paths: Vec<PathBuf>,
    rule: Rule,
    /// What the rule gives, once worked out; or what is wrong with it.
    plan: Result<Vec<ops::Renaming>, String>,
    /// Counts the rules, so a late plan of an old one is dropped.
    serial: u64,
    planned: u64,
    modal: Id<Modal<Files>>,
    /// The fields, once they are there.
    fields: Vec<Id<TextField>>,
}

#[derive(Clone, Copy)]
pub enum Field {
    Find,
    Replace,
    Template,
}

fn chips(rule: &Rule) -> Vec<String> {
    let case = match rule.case {
        Case::Kept => "kept",
        Case::Lower => "small",
        Case::Upper => "capitals",
        Case::Title => "title",
    };
    let regex = if rule.regex { "on" } else { "off" };
    vec!["Rename".into(), format!("Case: {case}"), format!("Regex: {regex}"), "Cancel".into()]
}

/// The list of what becomes what.
struct Plan;

impl Styled for Plan {}

impl Widget<Files> for Plan {
    type Event = ();

    fn flags(&self) -> Flags {
        Flags { as_painted: true, ..Flags::default() }
    }

    fn paint(&mut self, cx: &View<'_, Files>, canvas: &mut Canvas<'_>) {
        let Some(renaming) = &cx.app.renaming else { return };
        let theme = cx.theme();
        let ink = |color| TextStyle { fg: color, ..TextStyle::default() };
        let (dim, bright, wrong) = (ink(theme.dim), ink(theme.text), ink(theme.danger));
        let (width, height) = (canvas.width(), canvas.height());
        let plan = match &renaming.plan {
            Ok(plan) => plan,
            Err(error) => {
                canvas.text_fit(1, 0, width - 2, error, wrong);
                return;
            }
        };
        let half = (width - 5) / 2;
        // the troubled ones first: they are why nothing happens
        let troubled = plan.iter().filter(|one| one.problem.is_some());
        let rest = plan.iter().filter(|one| one.problem.is_none());
        let room = if plan.len() as i32 > height { height - 1 } else { height };
        for (row, one) in (0..room).zip(troubled.chain(rest)) {
            let old = shown(&one.from);
            let new = one.to.to_string_lossy();
            let same = one.from.file_name() == Some(&one.to);
            let (color, note) = match one.problem {
                Some(Problem::Name) => (wrong, "  no such name"),
                Some(Problem::Twice) => (wrong, "  twice"),
                Some(Problem::Taken) => (wrong, "  taken"),
                None if same => (dim, ""),
                None => (bright, ""),
            };
            canvas.text_fit(1, row, half, &old, dim);
            sign(canvas, Rect::new(half + 2, row, 1, 1), (Sign::ArrowRight, "→"), dim);
            canvas.text_fit(half + 4, row, width - half - 5, &format!("{new}{note}"), color);
        }
        if room < height {
            let more = format!("and {} more", plan.len() as i32 - room);
            canvas.text_fit(1, room, width - 2, &more, dim);
        }
    }
}

impl Files {
    pub fn rename_many(&mut self, ui: &mut Ui<Self>, paths: Vec<PathBuf>) {
        let rule = Rule { start: 1, ..Rule::default() };
        let mut modal = Modal::new(format!("Rename {} items", paths.len()));
        modal.chips = chips(&rule);
        modal.body_rows = 14;
        modal.force_width = Some(76);
        let modal = ui.open(modal);
        ui.on(modal, move |event| match event {
            ModalEvent::Chip(chip) => Some(Msg::RenameChip(chip)),
            ModalEvent::Dismissed => Some(Msg::Close(modal)),
            ModalEvent::Moved => None,
        });
        let body = ui.add(modal, Container::column());
        let fields = [
            (Field::Find, "Find", ""),
            (Field::Replace, "Replace", ""),
            (Field::Template, "Name as", "{name}{ext}   {n} numbers them"),
        ];
        let mut texts = Vec::new();
        for (field, label, hint) in fields {
            let row = ui.add(body, Container::row().height(1));
            ui.add(row, Label::new(label).width(10));
            let text = ui.add(row, TextField::new().placeholder(hint).grow(1.0));
            texts.push(text);
            ui.on(text, move |event| match event {
                TextEvent::Changed(text) => Some(Msg::RenameRule(field, text.clone())),
                TextEvent::Submitted(_) => Some(Msg::RenameChip(0)),
            });
        }
        ui.add(body, Label::new("").height(1));
        ui.add(body, Plan.grow(1.0));
        if let Some(first) = texts.first() {
            ui.focus(*first);
        }
        let (plan, serial, planned, fields) = (Ok(Vec::new()), 0, 0, texts);
        self.renaming = Some(RenameMany { paths, rule, plan, serial, planned, modal, fields });
        self.replan(ui);
    }

    /// Moves the keyboard round the fields and then the buttons, where digits and arrows choose.
    /// A modal's own Tab goes round its fields only, so it is taken before it gets there.
    pub fn rename_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) -> bool {
        let Some(renaming) = &self.renaming else { return false };
        let stops: Vec<WidgetId> = renaming
            .fields
            .iter()
            .map(|&field| field.into())
            .chain([renaming.modal.into()])
            .collect();
        let Some(at) = ui.focused().and_then(|id| stops.iter().position(|&stop| stop == id)) else {
            return false;
        };
        let by = match key.key {
            Key::Tab | Key::Down => 1,
            Key::BackTab | Key::Up => stops.len() - 1,
            _ => return false,
        };
        ui.focus(stops[(at + by) % stops.len()]);
        true
    }

    pub fn rename_rule(&mut self, ui: &mut Ui<Self>, field: Field, text: String) {
        let Some(renaming) = &mut self.renaming else { return };
        let rule = &mut renaming.rule;
        match field {
            Field::Find => rule.find = text,
            Field::Replace => rule.replace = text,
            Field::Template => rule.template = text,
        }
        self.replan(ui);
    }

    pub fn rename_chip(&mut self, ui: &mut Ui<Self>, chip: usize) {
        let Some(renaming) = &mut self.renaming else { return };
        let modal = renaming.modal;
        match chip {
            0 => return self.rename_all(ui),
            1 => {
                renaming.rule.case = match renaming.rule.case {
                    Case::Kept => Case::Lower,
                    Case::Lower => Case::Upper,
                    Case::Upper => Case::Title,
                    Case::Title => Case::Kept,
                }
            }
            2 => renaming.rule.regex = !renaming.rule.regex,
            _ => {
                self.renaming = None;
                ui.close(modal);
                return;
            }
        }
        let chips = chips(&renaming.rule);
        ui.with(self, modal, |modal, _| modal.chips = chips);
        self.replan(ui);
    }

    /// The plan reads the disk, so a thread of its own makes it.
    fn replan(&mut self, ui: &mut Ui<Self>) {
        let Some(renaming) = &mut self.renaming else { return };
        renaming.serial += 1;
        let (serial, paths) = (renaming.serial, renaming.paths.clone());
        let (rule, sender) = (renaming.rule.clone(), ui.sender());
        std::thread::spawn(move || {
            sender.post(Msg::RenamePlanned(serial, plan_rename(&paths, &rule)));
        });
    }

    pub fn rename_planned(&mut self, serial: u64, plan: Result<Vec<ops::Renaming>, String>) {
        let Some(renaming) = &mut self.renaming else { return };
        if serial == renaming.serial {
            (renaming.plan, renaming.planned) = (plan, serial);
        }
    }

    /// Whether the plan on screen is that of the rule on screen.
    #[cfg(test)]
    pub fn rename_chip_ready(&self) -> bool {
        self.renaming.as_ref().is_some_and(|one| one.planned == one.serial)
    }

    fn rename_all(&mut self, ui: &mut Ui<Self>) {
        let Some(renaming) = &self.renaming else { return };
        // never by a plan of an older rule than the one on screen
        if renaming.planned != renaming.serial {
            return;
        }
        let Ok(plan) = &renaming.plan else { return };
        if plan.iter().any(|one| one.problem.is_some()) {
            ui.toast("Some names cannot be given");
            return;
        }
        let renames: Vec<_> = plan
            .iter()
            .filter(|one| one.from.file_name() != Some(&one.to))
            .map(|one| (one.from.clone(), one.to.clone()))
            .collect();
        let modal = renaming.modal;
        self.renaming = None;
        ui.close(modal);
        if !renames.is_empty() {
            self.listing_mut().clear();
            self.start(ui, Op::Rename(renames));
        }
    }
}
