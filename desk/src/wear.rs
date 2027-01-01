//! Wearing the desktop's accents: each change of them goes from what is seen to what is to be.

use std::io;
use std::path::Path;

use qxtui::anim::{AnimId, Easing, Transition};
use qxtui::core::{App, Ui};

use crate::accent::{self, Accent, Colors, Eye};
use crate::home::Home;
use crate::title::Title;
use crate::{shade, xic};

/// What a program is told, and hands on to its [`Wearer`].
#[derive(Clone, Copy, Debug)]
pub enum News {
    /// The accents are to become these.
    Accent(Accent),
    /// They are these now.
    Shade(Colors),
}

/// Has the accents in the theme of a program.
#[derive(Default)]
pub struct Wearer {
    /// The change that is under way, and to what.
    fading: Option<(AnimId, Colors)>,
}

impl Wearer {
    /// Does what the news say. `message` makes news a message of the program, by which each step
    /// of a change comes back here.
    pub fn take<A: App>(&mut self, ui: &mut Ui<A>, news: News, message: fn(News) -> A::Msg) {
        let Accent { color, others, fade } = match news {
            News::Accent(accent) => accent,
            News::Shade(colors) => {
                self.fading = self.fading.filter(|(_, to)| *to != colors);
                return ui.set_theme(shade::worn(ui.theme(), colors));
            }
        };
        if let Some((earlier, _)) = self.fading.take() {
            ui.cancel(earlier);
        }
        let to = (color, others);
        if fade.is_zero() {
            return ui.set_theme(shade::worn(ui.theme(), to));
        }
        // from what is seen now, which may be on its way to another one
        let way = shade::way(shade::of(ui.theme()), to);
        let slowly =
            Transition { duration: fade, easing: Easing::InOutQuad, ..Transition::default() };
        let step = move |part| message(News::Shade(way(part)));
        self.fading = Some((ui.animate(0.0, 1.0, slowly, step), to));
    }

    /// Whether the colours are still on their way. What is costly to paint anew can take larger
    /// steps until they are there.
    pub fn is_fading(&self) -> bool {
        self.fading.is_some()
    }
}

/// From now on tells the program of the accents of the desktop on the monitor its window is on,
/// which is called `title`. Where there is no desktop to ask nothing comes.
pub fn follow<A: App>(ui: &Ui<A>, title: &Title, message: fn(News) -> A::Msg) -> io::Result<()>
where
    A::Msg: Send,
{
    let variable = |name: &str| std::env::var(name).ok();
    let Some(socket) = xic::socket(variable) else { return Ok(()) };
    let (sender, title) = (ui.sender(), title.name());
    std::thread::Builder::new().name("desk".into()).spawn(move || {
        let home = Home::of(Path::new("/proc"), std::process::id(), title, variable);
        accent::follow(&socket, Eye::new(home), |accent| {
            sender.post(message(News::Accent(accent)));
            true
        });
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use qxtui::Color;

    use super::*;

    /// A program that does nothing but wear them.
    #[derive(Default)]
    struct Mannequin(Wearer);

    impl App for Mannequin {
        type Msg = News;

        fn update(&mut self, ui: &mut Ui<Self>, news: News) {
            self.0.take(ui, news, |news| news);
        }
    }

    #[test]
    fn the_first_is_there_at_once_and_the_others_beside_it() {
        let mut ui = Ui::<Mannequin>::new(20, 4);
        let (mut app, text) = (Mannequin::default(), ui.theme().text);
        let [color, second, third] = [1, 2, 3].map(|grey| Color::rgb(grey, grey, grey));
        let accent = Accent { color, others: Some([second, third]), fade: Duration::ZERO };
        app.update(&mut ui, News::Accent(accent));
        assert_eq!(shade::of(ui.theme()), (color, Some([second, third])));
        assert_eq!(ui.theme().text, text, "all else is the theme's own");
        // one that takes its time does not jump
        let fade = Duration::from_secs(1);
        app.update(&mut ui, News::Accent(Accent { color: third, others: None, fade }));
        assert!(ui.theme().accent == color && app.0.is_fading());
        app.update(&mut ui, News::Shade((third, None)));
        assert!(ui.theme().accent == third && !app.0.is_fading(), "it is there");
        app.update(&mut ui, News::Accent(Accent { color: third, others: None, ..accent }));
        assert_eq!(shade::of(ui.theme()), (third, None));
        assert!(!app.0.is_fading());
    }
}
