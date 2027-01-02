//! What comes of it as a file: the picture as it is seen, in the way and the place one wants it, or
//! all of its layers, to go on with another day.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use qxtui::core::Ui;
use qxtui::widgets::{Prompt, PromptEvent};

use super::{Act, Msg, Shots, Source, Tool, at_home};
use crate::history::Doc;
use crate::save::{self, Export, Format};
use crate::scene::finished;
use crate::work::{ENDING, Work};

/// How large the file would be.
#[derive(Default)]
pub struct Weight {
    /// What was weighed last, or is on the scales.
    of: Option<(Doc, Export)>,
    pub bytes: Option<usize>,
    pub is_busy: bool,
}

/// What was saved, and whether that is all of its layers.
pub type Saved = (PathBuf, bool);

/// Where the picture was that was opened first, by the name it had: what is made of it goes beside it.
fn origin(source: &Source, name: Option<&str>) -> io::Result<PathBuf> {
    match source {
        Source::File(path) => {
            // a name that came out of a file leads to no other folder
            let name = name.and_then(|name| Path::new(name).file_name());
            Ok(name.map_or_else(|| path.clone(), |name| path.with_file_name(name)))
        }
        Source::Copy(_) => {
            let folder = save::folder(|name| std::env::var(name).ok());
            let folder = folder.ok_or_else(|| io::Error::other("there is no home"))?;
            std::fs::create_dir_all(&folder)?;
            Ok(folder.join("copy.png"))
        }
    }
}

/// Writes it where one wants it. What lies there is written over only where that is what this very
/// program saved there.
fn write(to: PathBuf, own: Option<&PathBuf>, bytes: &[u8]) -> io::Result<PathBuf> {
    match own == Some(&to) {
        true => save::again(&to, bytes)?,
        false => save::new(&to, bytes)?,
    }
    Ok(to)
}

fn why(error: &io::Error) -> String {
    match error.kind() {
        io::ErrorKind::AlreadyExists => "there is something of that name already".into(),
        io::ErrorKind::NotFound => "there is no such folder".into(),
        _ => error.to_string(),
    }
}

impl Shots {
    /// What it is saved as, unless more can be seen through it than that allows.
    pub fn format(&self) -> Format {
        let is_photo = self.base.as_ref().is_ok_and(|base| base.is_photo);
        self.export.format.unwrap_or(if is_photo { Format::Jpeg } else { Format::Png })
    }

    /// What the file tells of the picture beside its pixels.
    pub fn tells(&self) -> String {
        let Ok(base) = &self.base else { return String::new() };
        let told = base.about.kept(self.export.keeps).told();
        match told.is_empty() {
            _ if base.about.is_empty() => "The file that was opened says nothing of it.".into(),
            true => "It says nothing of when, how or where it was taken.".into(),
            false => told,
        }
    }

    /// Saves it as what it is: with its layers where there is a file that has them, or else as a
    /// picture.
    pub fn save(&mut self, ui: &mut Ui<Self>) {
        match self.work.is_some() {
            true => self.save_layers(ui, None),
            false => self.save_picture(ui, None),
        }
    }

    /// Saves what is seen: where that was saved before, or beside what was opened.
    pub fn save_picture(&mut self, ui: &mut Ui<Self>, to: Option<PathBuf>) {
        let Ok(base) = &self.base else { return };
        let (base, fonts, doc) = (Arc::clone(base), self.fonts.clone(), self.history.now.clone());
        let (source, name) = (self.source.clone(), self.name.clone());
        let (saved, export) = (self.saved.clone(), self.export);
        self.busy = true;
        if self.work.is_none() {
            self.safe = doc.clone();
        }
        ui.spawn(move |_| {
            let save = || {
                let made = finished(&base, &doc, fonts.as_deref());
                let (bytes, ending) = save::packed(&made, &base, export)?;
                let is_such = |saved: &PathBuf| saved.extension().is_some_and(|was| was == ending);
                match to.or(saved.clone().filter(is_such)) {
                    Some(to) => write(to, saved.as_ref(), &bytes),
                    None => {
                        let of = origin(&source, name.as_deref())?;
                        save::beside(&of, " edited", ending, &bytes)
                    }
                }
            };
            Msg::Saved(save().map(|path| (path, false)).map_err(|error| why(&error)))
        });
    }

    /// Saves it as it is, each layer by itself: over the file that has them, or as one of its own.
    pub fn save_layers(&mut self, ui: &mut Ui<Self>, to: Option<PathBuf>) {
        let Ok(base) = &self.base else { return };
        let (base, doc, work) = (Arc::clone(base), self.history.now.clone(), self.work.clone());
        let (source, name, fonts) = (self.source.clone(), self.name.clone(), self.fonts.clone());
        self.busy = true;
        self.safe = doc.clone();
        ui.spawn(move |_| {
            let save = || {
                let of = origin(&source, name.as_deref())?;
                let name = of.file_name().map(|name| name.to_string_lossy().into_owned());
                let bytes = Work { base, doc, name }.packed(fonts.as_deref());
                let bytes = bytes.ok_or_else(|| io::Error::other("it is too large"))?;
                match to.or(work.clone()) {
                    Some(to) => write(to, work.as_ref(), &bytes),
                    None => save::beside(&of, "", ENDING, &bytes),
                }
            };
            Msg::Saved(save().map(|path| (path, true)).map_err(|error| why(&error)))
        });
    }

    /// Asks where it is to go.
    pub fn ask_where(&self, ui: &mut Ui<Self>) {
        let Ok(of) = origin(&self.source, self.name.as_deref()) else { return };
        let stem = of.file_stem().unwrap_or_default().to_string_lossy();
        let usual = of.with_file_name(format!("{stem} edited.{}", self.format().ending()));
        let to = self.saved.clone().unwrap_or(usual);
        let home = std::env::home_dir();
        let text = match home.as_ref().and_then(|home| to.strip_prefix(home).ok()) {
            Some(below) => format!("~/{}", below.display()),
            None => to.display().to_string(),
        };
        let prompt = Prompt::new("Where to? Its ending says as what.", "/the/way/to/it.jpg");
        let prompt = ui.open(prompt.text(&text));
        ui.on(prompt, |said| match said {
            PromptEvent::Submitted(path) => Some(Msg::Where(path)),
            _ => None,
        });
    }

    /// Saves it there, as what the ending says.
    pub fn save_as(&mut self, ui: &mut Ui<Self>, text: &str) {
        if self.busy {
            self.said = Some(("Something else is still on its way out: ask again".into(), true));
            return;
        }
        let Ok(of) = origin(&self.source, self.name.as_deref()) else { return };
        let to = at_home(text.trim(), std::env::home_dir());
        // what has no folder goes beside the picture
        let to = of.parent().unwrap_or(&of).join(to);
        let ending = to.extension().unwrap_or_default().to_string_lossy().into_owned();
        if ending.eq_ignore_ascii_case(ENDING) {
            return self.save_layers(ui, Some(to));
        }
        let to = match Format::by_ending(&ending) {
            Some(format) => {
                self.export.format = Some(format);
                to
            }
            None => {
                let name = to.file_name().unwrap_or_default().to_string_lossy();
                to.with_file_name(format!("{name}.{}", self.format().ending()))
            }
        };
        self.save_picture(ui, Some(to));
    }

    pub fn has_saved(&mut self, ui: &mut Ui<Self>, done: Result<Saved, String>) {
        self.busy = false;
        let is_done = done.is_ok();
        let leaves = std::mem::take(&mut self.leaves);
        match done {
            Ok((path, has_layers)) => {
                let told = save::told(&path, std::env::home_dir().as_deref());
                let more = match has_layers {
                    true => ", with all its layers",
                    false if self.says_where() => ", which also says where it was taken",
                    false => "",
                };
                self.said = Some((format!("Saved as {told}{more}"), false));
                match has_layers {
                    true => self.work = Some(path),
                    false => self.saved = Some(path),
                }
                if self.tool == Tool::Save {
                    self.take(self.before);
                }
                if leaves {
                    self.act(ui, Act::Close);
                }
            }
            Err(why) => self.failed(format!("Not saved: {why}")),
        }
        self.go_on(ui, is_done);
    }

    /// Whether the picture tells whoever gets it where it was taken.
    fn says_where(&self) -> bool {
        let is_told =
            |base: &Arc<crate::base::Base>| base.about.kept(self.export.keeps).has_place();
        self.base.as_ref().is_ok_and(is_told)
    }

    /// Has it be known how large the file would be, as soon as nothing changes any more.
    pub fn want_weight(&mut self, ui: &mut Ui<Self>) {
        let is_known =
            |(doc, export): &(Doc, Export)| *doc == self.history.now && *export == self.export;
        if self.weight.is_busy || self.has_hand() || self.weight.of.as_ref().is_some_and(is_known) {
            return;
        }
        let Ok(base) = &self.base else { return };
        let (base, fonts, doc) = (Arc::clone(base), self.fonts.clone(), self.history.now.clone());
        let export = self.export;
        self.weight.of = Some((doc.clone(), export));
        self.weight.is_busy = true;
        ui.spawn(move |_| {
            let made = finished(&base, &doc, fonts.as_deref());
            Msg::Weighed(save::packed(&made, &base, export).ok().map(|(bytes, _)| bytes.len()))
        });
    }

    pub fn has_weighed(&mut self, bytes: Option<usize>) {
        (self.weight.bytes, self.weight.is_busy) = (bytes, false);
    }
}
