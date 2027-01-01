use std::path::PathBuf;

use desk::accent;
use shots::app::Source;
use shots::pixels::Pixels;
use shots::scene::Base;
use shots::{deliver, save};

const HELP: &str = "\
Cuts a screenshot, points at things in it, and hides what is nobody's business.

usage: shots [--accent COLOUR] [FILE | --copy ID]

  FILE              the picture, a PNG; without one the newest screenshot
  --copy ID         one of the copies xic keeps, as `copies` calls it
  --accent COLOUR   mark things in this colour, as #rrggbb. Without it shots
                    takes the accent xic and xiq have on the monitor it is on,
                    and changes with it; where there is none, its theme's own
  --version         say which version it is

Enter copies what came of it and closes, Ctrl+S saves it beside the picture,
which itself stays as it is. The wheel looks closer, its button moves the
picture, and the letters that stand out are keys.";

fn main() -> std::io::Result<()> {
    let mut words = std::env::args_os().skip(1);
    let (mut accent, mut source) = (None, None);
    while let Some(word) = words.next() {
        let text = word.to_string_lossy().into_owned();
        let (option, mut value) = match text.split_once('=') {
            Some((option, value)) if option.starts_with("--") => (option, Some(value.to_owned())),
            _ => (&*text, None),
        };
        let mut of = || value.take().or_else(|| Some(words.next()?.to_string_lossy().into_owned()));
        match option {
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            "--version" | "-V" => {
                println!("shots {}", env!("SOURCE_VERSION"));
                return Ok(());
            }
            "--accent" => {
                let color = of().unwrap_or_default();
                accent = Some(accent::parse(&color).unwrap_or_else(|| {
                    fail(&format!("{color} is no colour: it is written as #rrggbb"))
                }));
            }
            "--copy" => match of().and_then(|id| id.parse().ok()) {
                Some(id) => source = Some(Source::Copy(id)),
                None => fail("--copy is followed by the number of a copy"),
            },
            _ if option.starts_with('-') => fail(&format!("that is not known: {text}\n\n{HELP}")),
            _ => source = Some(Source::File(PathBuf::from(word))),
        }
    }
    let source = source.or_else(|| {
        let folder = save::folder(|name| std::env::var(name).ok())?;
        save::newest(&folder).map(Source::File)
    });
    let (source, base) = match source {
        Some(source) => {
            let base = open(&source);
            (source, base)
        }
        None => (Source::Copy(0), Err("There is no screenshot yet: Print takes one".to_owned())),
    };
    shots::app::run((source, base), accent)
}

/// The picture, or why there is none, which is said in the window: whoever opened that by a key
/// sees nothing else.
fn open(source: &Source) -> Result<Base, String> {
    let bytes = match source {
        Source::File(path) => {
            std::fs::read(path).map_err(|why| format!("{}: {why}", path.display()))?
        }
        Source::Copy(id) => deliver::copied(*id)?,
    };
    let picture =
        Pixels::of_png(bytes).ok_or("This is no picture that can be read: shots opens PNGs")?;
    Ok(Base::new(picture))
}

fn fail(why: &str) -> ! {
    eprintln!("shots: {why}");
    std::process::exit(2)
}
