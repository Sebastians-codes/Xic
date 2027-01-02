use std::path::PathBuf;

use desk::accent;
use shots::app::Source;
use shots::base::Base;
use shots::pixels::Pixels;
use shots::{deliver, open, save};

const HELP: &str = "\
Edits a picture, in layers with masks and filters: cuts, turns and lights it,
paints on it, points at things in it, and hides what is nobody's business.

usage: shots [--accent COLOUR] [FILE | --copy ID]

  FILE              the picture; without one the newest screenshot. PNGs are
                    read by shots itself, photos and all others by ffmpeg
  --copy ID         one of the copies xic keeps, as `copies` calls it
  --accent COLOUR   mark things in this colour, as #rrggbb. Without it shots
                    takes the accent xic and xiq have on the monitor it is on,
                    and changes with it; where there is none, its theme's own
  --version         say which version it is

Enter copies what came of it and closes, Ctrl+S saves it beside the picture,
which itself stays as it is. What is saved is one flat picture: the layers go
as the window closes. All there is stands in the menus and below a right click,
with its key. The wheel looks closer, its button moves the picture.

  V move   Q select   W wand    H brush   E eraser   J clone   D gradient
  A arrow  L line     B box     O oval    P pen      M marker  T text
  N number U hide     S spot    Z lens    C crop     G light   K looks
  X filters           R frame

  1 to 7, + and -   another colour, another width; I takes a colour from the
                    picture, F draws in the tool's other way
  arrows            move what is chosen, or go to a slider and slide it; with
                    Shift ten times as far
  Ctrl+A, Ctrl+I    choose all of the picture, or the other way round; with
                    Shift+A nothing. Del takes out what is chosen
  Ctrl+J            a copy of the layer, or of what is chosen of it; with
                    Shift that is cut out and moved to a layer of its own
  Ctrl+V            lay the picture on the clipboard over this one
  Ctrl+E            merge a layer with the one below; with Shift all of them
  [ and ], F2       lay a layer lower or higher, name it
  Y, 0, Tab         the picture as it was, all of it, without the panel
  Ctrl+Z, Ctrl+Y    undo and redo";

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
    let picture = match source {
        Source::File(path) => open::picture(path)?,
        Source::Copy(id) => {
            Pixels::of_png(deliver::copied(*id)?).ok_or("This copy is no picture")?
        }
    };
    Ok(Base::new(picture))
}

fn fail(why: &str) -> ! {
    eprintln!("shots: {why}");
    std::process::exit(2)
}
