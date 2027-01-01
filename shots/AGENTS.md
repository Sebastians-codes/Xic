# shots: rules for working here

Cuts a screenshot, points at things in it and hides what is private, in a few seconds. Rust, on the
Rust QxTui.

It lives in xic's repository and is installed with it. The rules here hold for this folder; those of
`xic/CLAUDE.md` are for xic. What it knows of the desktop comes from `../desk` (see its `AGENTS.md`).

## What it does and what it does not
- It opens from the Edit button of a screenshot's notification, from a picture in `copies`, by
  `shots FILE`, and without a file on the newest screenshot.
- The picture it was given is never changed. What came of it goes on the clipboard (Enter) or beside
  the picture under a name that nothing has (Ctrl+S); saving once more goes over that one alone.
- It is no paint program. Each tool is one that a screenshot needs; what is rarely wanted is left out.
- What is blurred can't be had back from the picture: it is made of the means of large squares, and
  not of the pixels softened. A blur lies below all other marks, whatever came first.
- Nothing is lost unasked: closing asks where something was drawn since it was last copied or saved.

## Parts
    pixels  a picture in memory, PNG in and out. Pure
    view    which part of the picture is in sight, and how large. Pure
    marks   what is drawn: arrow, box, pen, text, blur; where each is taken and how it is pulled. Pure
    history the piece that is kept and the marks, step by step back and again. Pure
    draw    lines and shapes by their distance from each pixel, soft edges and shadows. Pure
    letters the font, and where its letters go
    scene   a picture with its marks, for the screen at any size and whole for the file: one way for
            both, so that what one sees is what comes of it
    painter the thread that paints what is in sight, only the newest view of it
    save    where pictures come from and go to
    deliver to the clipboard: xic keeps it, or `wl-copy` does
    app     the only part that draws or knows QxTui: the state, and what is told to it. In it:
            bar     tools, colours and widths
            stage   the picture, the mouse, and the glide from view to view
            hand    what the mouse does: draws, pulls, cuts, moves
            typing  writing on the picture
            foot    what can be done, what came of it, and how large the picture is

## Rules
- A mark is in pixels of the picture, never of the screen: it stays where it is as one looks closer.
  How near one must be to take it is in pixels of the screen.
- One drag is one step back, and so is one text. What slips is no mark and no step.
- A colour or a width that is chosen changes the chosen mark too, and is the next one's.
- Each tool has a letter, which stands out in its name. While one writes, letters are letters.
- Lines are as wide as they look on a usual picture, so wider on a large one.
- Painting is not done on the main thread, and neither are encoding and saving.
- It looks like pulse, files and copies: no boxes, no solid ground, what is chosen stands on a line with
  light on it (`desk::sketch`), and the view glides (`desk::glide`).
- Tests paint, save and copy for themselves: none touches the clipboard or the user's pictures.

## Rust
- Edition 2024, no warnings, `make check` green, rustfmt decides the layout, no unsafe.
- Dependencies: std, `desk`, `qxtui`, xic's `png`, `ab_glyph` for the letters. Any other needs the
  user's yes.
- Comments say why, never what.
