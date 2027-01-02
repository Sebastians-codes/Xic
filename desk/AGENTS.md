# desk: what our programs know of the desktop

A crate that every program for the terminal that lives in xic's repository is built with, so that all
have the same colours at the same moment and mark and move things alike. What two of them would ask the desktop belongs here; what
only one does stays there.

## A new program
1. `desk = { path = "../desk" }` among its dependencies, its name in `scripts/source-version.sh` and
   `scripts/install-built.sh`, and in the loop of `install.sh`.
2. A `desk::Wearer`, and a message `Desk(desk::News)` that `update` hands to `Wearer::take`.
3. Where it starts: `let title = desk::Title::new("name")?;` before the `Ui`, then
   `desk::follow(&ui, &title, Msg::Desk)?;`.

From then on the accent is `theme.accent`, `shade::level(theme)` is for how much there is of something
and `shade::mark(theme)` for what stands out: as in xiq (`xiq/ARCHITECTURE.md`, One border, one accent).
Kinds of things can share out `shade::all(theme)` where `shade::several(theme)`; with one accent in use
that is no way to tell them apart.

## Parts
    xic     one question to xic's control socket, and its answer
    home    which of xic's windows a program is in, and so on which monitor: by the processes it was
            started by, in hyq by that one's name, else by its title. Pure but for `Home::of`
    title   what its window is called, for that
    accent  the accents xic tells of, on the monitor the program is on, and each change of them
    shade   the accents in a theme. Pure
    wear    the change from the accents that are seen to others, and the thread that looks
    copies  what was copied, asked of `xic copies`: what can be asked and what is told. Only `copies`
            and `shots` are answered
    sketch  drawing by pixels where a cell can have them, by dots where not: curves as one line, light
            under them, the line with light that marks what is chosen (`Shelf`) and leads from there to
            what is shown of it, large figures. Pure
    beat    frames that follow each other for as long as something of a widget moves
    glide   how far something goes on its way in a frame, the same for all, so that nothing jumps. Pure

## Rules
- Without xic, or with one that does not know a question, nothing is said and nothing is an error.
- No asking on the main thread.
- Colours are taken from the theme as they are painted: whoever keeps one has an old one. What is
  costly to paint anew can take larger steps while `Wearer::is_fading`.
- It knows nothing of any one program.
- A change here is a change of every program that has it: run the `make check` of each.
- Edition 2024, no warnings, `make check` green, rustfmt decides the layout, no unsafe. Dependencies:
  std and `qxtui`. Comments say why, never what. Tests never read the real /proc nor ask the real xic.
