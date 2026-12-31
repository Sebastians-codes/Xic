//! The viewer opened on its own, for the files it is given.

use std::io;
use std::path::PathBuf;

use qxtui::core::{App, Ui};
use qxtui::terminal::{KeyEvent, PosixTerminal};
use qxtui::widgets::Label;

use super::{Preview, Thumbs, Types, Viewer, ViewerEvent};

struct Alone;

impl App for Alone {
    type Msg = ();

    fn update(&mut self, ui: &mut Ui<Self>, (): ()) {
        ui.quit();
    }

    fn on_key(&mut self, ui: &mut Ui<Self>, key: &KeyEvent) {
        if key.is_ctrl('c') {
            ui.quit();
        }
    }
}

/// Shows `paths` one at a time in the terminal, until it is closed.
pub fn view(paths: Vec<PathBuf>, types: Types, thumbs: Thumbs) -> io::Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let mut ui = Ui::<Alone>::new(80, 24);
    ui.connect(PosixTerminal::new()?)?;
    // asked at once, so that the answer is there when the first picture is
    ui.pictures_can();
    ui.root(Label::new(""));
    let shelf = thumbs.shelf().clone();
    let viewer = ui.open(Viewer::new(Preview::new(types, thumbs), paths, 0));
    ui.on(viewer, |event| matches!(event, ViewerEvent::Closed { .. }).then_some(()));
    ui.run(&mut Alone);
    drop(ui);
    shelf.finish();
    Ok(())
}
