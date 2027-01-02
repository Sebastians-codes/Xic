# shots: rules for working here

Edits a picture, in layers with masks and filters: cuts, turns, straightens, lights and frames it, heals
and paints on it, points at things in it and hides what is private. A screenshot is done in a few
seconds all the same: nobody has to know of layers to draw an arrow. Rust, on the Rust QxTui.

It lives in xic's repository and is installed with it. The rules here hold for this folder; those of
`xic/CLAUDE.md` are for xic. What it knows of the desktop comes from `../desk` (see its `AGENTS.md`).

## What it does and what it does not
- It opens from the Edit button of a screenshot's notification, from a picture in `copies`, by
  `shots FILE`, and without a file on the newest screenshot.
- The picture it was given is never changed. What came of it goes on the clipboard (Enter) or beside
  the picture under a name that nothing has (Ctrl+S); saving once more goes over that one alone.
- It opens what `ffmpeg` can read. What is made of a photo is saved as a JPEG unless something can be
  seen through, all else as a PNG; the save page (Ctrl+Shift+S) has another format, how good it is, and
  says how large the file gets.
- A saved photo tells what the first one told: when, with what, where, and what its colours mean. The
  page can leave out where, or all but the colours. What is told is written anew from facts that are
  known (`about`) and never passed on as it was: a camera puts a small picture of the whole in there.
- The layers can be kept too, in a `.shots` file beside the picture (`work`). Ctrl+S then saves that one.
  It has all that is hidden in full, and says so where it is made: it is to go on with, not to give away.
  In front of it stands what it looks like, as a PNG, which has nothing of what is hidden: `files` shows
  that by itself, so the first 24 bytes and where that PNG is stay as they are in every version.
- It edits one picture, made of layers: the picture itself, others laid on it, paint, marks, and filters
  and light for all that is below them. Each can have a mask, an opacity and one of ten ways to lie
  over the rest. Layers can be in a group, which has these too, and is moved, sized, hidden, copied and
  merged as one.
- Each tool does one thing that is seen at once, has one way it usually draws and at most one other, and
  little to set. Only a text has more: its font, and how that stands.
- All that is done is kept beside the picture until it is saved (`history::Doc`) and can be changed: what
  was drawn is taken again, a dial slid back, a piece cut larger.
- What is hidden can't be had back from the picture: it is made of the means of large squares, and
  not of the pixels softened. It hides in all layers, whatever lies over the other, has no mask, no
  opacity and no other way to lie there, and is baked into whatever is copied, cut out or merged.
- Nothing is lost unasked: closing asks where something was drawn since it was last copied or saved.

## Parts
    pixels  a picture in memory, PNG in and out. Pure
    open    pictures of all other kinds, by `ffmpeg`, and the JPEG or WebP one is saved as
    about   what the file of a photo tells beside its pixels, read and written anew. Pure
    unpack  what is packed in a PNG beside its pixels. Pure
    work    a picture with all of its layers as a file, and back. Pure
    view    which part of the picture is in sight, and how large. Pure
    shape   how it lies: mirrored, turned, leaning, seen from another side; where each place is then. Pure
    tune    its light and colours, the looks made of them, and the light a picture wants. Pure
    curve   the line that makes each light another one, and how much there is of each. Pure
    stand   the ground it stands on, its margin, corners and shadow. Pure
    marks   what is drawn; where each is taken and how it is pulled. Pure
    layers  what a picture is made of, one over the other, and how each lies there. Pure
    groups  layers that go together: what is in which, and how one is moved in and out. Pure
    mask    what of a layer is seen and what is chosen of a picture, kept as it was drawn. Pure
    wand    what hangs together with a place, and by itself up to where. Pure
    cut     the cheapest line between what is surely one thing and what is surely not. Pure
    thing   a whole thing by a piece of it, or by what was painted over, and what of a piece goes with a
            place. Pure
    rim     the outline of what was found, down to the share each pixel has in it. Pure
    heal    a smooth light from all around a place, and where the fine of it can be taken from. Pure
    mix     how one layer lies over what is below it. Pure
    filter  what can be made of all that lies below. Pure
    history all that was done to a picture, step by step back and again. Pure
    draw    lines and shapes by their distance from each pixel, soft edges and shadows. Pure
    letters the fonts, and where their letters go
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
            touch   what it does with layers: paints, heals, chooses a piece, moves, sizes and turns
            wave    what it does with the wand, and what a click would take
            bend    what it and the keys do with the line of the curves
            ink     the colours there are, and the one that is written
            wheel   the wheel one takes any other from
            edits   what is done with layers, masks and what is chosen
            groups  the rows of the list, what is marked in it, and what is done with groups
            typing  writing on the picture, and the font of that
            export  the save page, and what is saved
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
- A group lies right above those that are in it, and none is in another. It changes nothing by being
  one: only what it is given does. One that is told to (`Kind::Group(true)`) has its filters change what
  is in it alone. Every change of the order goes through `Doc`, which keeps groups whole.
- A corner that is pulled by itself goes where the hand goes, as long as the shape is one that something
  flat can have, seen from somewhere. What has a mask, or is paint, is first made a picture of what is
  seen of it. Where the corners are is kept and not the pixels, so it is as sharp as it can be and can
  be taken back. What is drawn has its own handles, and is a picture once it is told to.
- A picture that leans keeps its format and its middle, and one that is tilted the largest piece there is
  without an empty corner, wherever that lies.
- What is healed or cloned is kept as a stroke and where it takes from, and is made anew of what lies
  below each time: it goes along with the light and never has a pixel that is hidden. Where a healing
  stroke takes from is looked for once, as the button is let go.
- Hiding comes before the light: what is blurred is so before anything else is made of it.
- What is chosen of a picture is what the brush, the eraser, a gradient, Del, a new mask and a new filter
  are about, and nothing outside it changes. Nothing chosen means all of it.
- The wand takes rather too little than too much: another click in the same place takes more, and what was
  too much has to be found and taken away. So one click takes what is alike, the next the whole thing, and
  what comes is seen before. The last touch is the one that is meant, whatever an earlier one said there.
- Where the wand stops, and how its outline is fitted, is measured and not guessed: on many clicks at
  random places of many pictures, and on outlines that are known. One nice picture proves nothing.
- An outline is fitted in all pixels of the picture, also where the wand saw a smaller one, and what is
  between two strands of hair is not in. What is right at an edge has as much of it as its colour tells.
- What is half in at such an outline is half of something else. Where a layer is painted it gets the colour
  of the thing alone there (`rim::freed`), worked out each time from the mask (`Mask::edge`): nothing of it
  is kept, and an edge that is soft because one wants it so stays as it is.
- A colour from the wheel is kept beside the others once something is drawn with it. Where there is no
  room for the wheel there are its three dials.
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
- Painting, making small pictures, merging, the wand, healing, asking for the fonts, encoding and saving
  are not done on the main thread.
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
