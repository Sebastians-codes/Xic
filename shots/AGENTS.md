# shots: rules for working here

Edits a picture, in layers with masks and filters: cuts, turns, lights and frames it, paints on it, points
at things in it and hides what is private. A screenshot is done in a few seconds all the same: nobody has
to know of layers to draw an arrow. Rust, on the Rust QxTui.

It lives in xic's repository and is installed with it. The rules here hold for this folder; those of
`xic/CLAUDE.md` are for xic. What it knows of the desktop comes from `../desk` (see its `AGENTS.md`).

## What it does and what it does not
- It opens from the Edit button of a screenshot's notification, from a picture in `copies`, by
  `shots FILE`, and without a file on the newest screenshot.
- The picture it was given is never changed. What came of it goes on the clipboard (Enter) or beside
  the picture under a name that nothing has (Ctrl+S); saving once more goes over that one alone.
- It opens what `ffmpeg` can read. What is made of a photo is saved as a JPEG unless something can be
  seen through, all else as a PNG.
- It edits one picture, made of layers: the picture itself, others laid on it, paint, marks, and filters
  and light for all that is below them. Each can have a mask, an opacity and one of ten ways to lie
  over the rest. They live as long as the window does: what is saved is one flat picture.
- Each tool does one thing that is seen at once, has one way it usually draws and at most one other, and
  little to set.
- All that is done is kept beside the picture until it is saved (`history::Doc`) and can be changed: what
  was drawn is taken again, a dial slid back, a piece cut larger.
- What is hidden can't be had back from the picture: it is made of the means of large squares, and
  not of the pixels softened. It hides in all layers, whatever lies over the other, has no mask, no
  opacity and no other way to lie there, and is baked into whatever is copied, cut out or merged.
- Nothing is lost unasked: closing asks where something was drawn since it was last copied or saved.

## Parts
    pixels  a picture in memory, PNG in and out. Pure
    open    pictures of all other kinds, by `ffmpeg`, and the JPEG a photo is saved as
    view    which part of the picture is in sight, and how large. Pure
    shape   how it lies: mirrored, turned, leaning; where each place is then. Pure
    tune    its light and colours, the looks made of them, and the light a picture wants. Pure
    stand   the ground it stands on, its margin, corners and shadow. Pure
    marks   what is drawn; where each is taken and how it is pulled. Pure
    layers  what a picture is made of, one over the other, and how each lies there. Pure
    mask    what of a layer is seen and what is chosen of a picture, kept as it was drawn; the wand. Pure
    mix     how one layer lies over what is below it. Pure
    filter  what can be made of all that lies below. Pure
    history all that was done to a picture, step by step back and again. Pure
    draw    lines and shapes by their distance from each pixel, soft edges and shadows. Pure
    letters the font, and where its letters go
    base    the picture itself, near and from afar, and made over as it lies. Pure
    veil    what is hidden. Pure
    scene   a picture with all that was done, for the screen at any size and whole for the file: one way
            for both, so that what one sees is what comes of it
    painter the thread that paints what is in sight, only the newest view of it, and counts its lights
    save    where pictures come from and go to
    deliver to the clipboard: xic keeps it, or `wl-copy` does
    app     the only part that draws or knows QxTui: the state, and what is told to it. In it:
            tools   the tools: names, keys, their two ways, what one is told of them. Pure
            dial    what can be slid, from the light to a margin, and the small pictures. Pure
            lay     where all of that stands, in a wide window and in a small one. Pure
            signs   the sign of each tool and button
            board   draws it, and is what the mouse does there
            menus   the menus above the picture, and those below a right click
            small   the small pictures to choose a look or a ground from
            thumbs  the small pictures in the list of the layers
            stage   the picture, the mouse, and the glide from view to view
            hand    what the mouse does on it with marks: draws, pulls, cuts, moves
            touch   what it does with layers: paints, chooses a piece, moves, sizes and turns
            edits   what is done with layers, masks and what is chosen
            typing  writing on the picture
            foot    what can be done, and what came of it

## Rules
- A mark is in pixels of the picture, never of the screen: it stays where it is as one looks closer.
  How near one must be to take it is in pixels of the screen.
- One drag is one step back, and so is one text, and all that is done with one dial, one after the other.
  What slips is no mark and no step.
- A colour, a width or a way that is chosen changes the chosen mark too, and is the next one's. While a
  mark is chosen, what there is to set is that of the mark.
- What shows a handle can be pulled by it. What has no shape to change, as a text, a number and a lens,
  gets larger and smaller by it, and a text's corner across stays where it is.
- What is drawn goes along as the picture is turned or leans. What hides something then hides at least
  that.
- Hiding comes before the light: what is blurred is so before anything else is made of it.
- What is chosen of a picture is what the brush, the eraser, a gradient, Del, a new mask and a new filter
  are about, and nothing outside it changes. Nothing chosen means all of it.
- What slides goes to the layer that is highlighted: its own light where it has some, and the picture's
  where it has none. What can't come of anything is faint or can't be had, and never does nothing.
- Masks and what is chosen are kept as they were drawn, never as pixels of the screen: sharp at any size.
- Each tool has a letter, told as the mouse rests on it. While one writes, letters are letters.
- All that can be done stands in a menu with its key (`menus`), and what a right click offers is what can
  be done there. A test goes through every one of them.
- All that the mouse does on the board keys do too: arrows go from dial to dial and slide them, figures
  choose among what stands beside each other.
- Tools at the left, what there is to set and the layers at the right; above the picture where the window
  is small. Nothing lies on something else, and where there is no room for all dials the chosen one is
  there. `lay` has a test for that. What changes the room of a part says so by `Shots::arrange`, as a
  widget is asked for its own only when its rectangle changes.
- Lines are as wide as they look on a usual picture, so wider on a large one.
- Painting, making small pictures, merging, the wand, encoding and saving are not done on the main thread.
- It is the one of the four that looks like a program with a mouse: menus, cards, buttons, sliders and
  signs, in the tones, accents and round shapes the others have (`desk::sketch`), and the view glides
  (`desk::glide`). The picture is the brightest thing there is. Where a terminal draws nothing, letters
  stand for the signs.
- Tests paint, save and copy for themselves: none touches the clipboard or the user's pictures. One does
  whatever comes at random, and all of it has to hang together, go back and come again (`tests/any`).

## Rust
- Edition 2024, no warnings, `make check` green, rustfmt decides the layout, no unsafe.
- Dependencies: std, `desk`, `qxtui`, xic's `png`, `ab_glyph` for the letters. Any other needs the
  user's yes.
- Comments say why, never what.
