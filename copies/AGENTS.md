# copies: rules for working here

What was copied, to copy it again: a small window that comes with a key, and goes as soon as
something is chosen. Rust, on the Rust QxTui.

It lives in xic's repository and is installed with it. The rules here hold for this folder; those of
`xic/CLAUDE.md` are for xic. What it knows of the desktop comes from `../desk` (see its `AGENTS.md`).

## It keeps nothing
- xic keeps the copies, in memory (`xic copies`), and this only shows them: over a socket that answers
  nobody else, in the words of `desk::copies`. Nothing of a copy is ever written to a file, said in an
  error, or handed to another program.
- Of each it knows how it begins. The rest is asked for when it is chosen, and for a text when words
  are looked for in it.
- A keeper that goes and comes back is asked again each second, and it is said meanwhile why nothing is
  there: no xic, or no answer.

## Parts
    item    one copy as it is shown: text, code, link, colour, files or picture, its two lines and its
            size. Pure
    link    an address taken apart: who is asked, the way there, what is asked for. Pure
    file    what a file is, as far as its name tells. Pure
    page    the chosen copy in rows, each kind in its own way, in tones and not in colours. Pure
    shelf   the copies in their order, and which of them have the words that are typed. Pure
    picture a PNG made as large as its room, with round corners. Pure
    wrap    a text in rows. Pure
    words   how sizes and times are said. Pure
    app     the only part that draws or knows QxTui: the state, and what is told to it. In it:
            find    the line one types into, which always has the keys, and the kinds there are
            list    the copies, newest first, and the line that leads from the chosen one
            whole   the chosen one, whole
            look    the sign and the colour of each kind, as files has them
            foot    what can be done, and what is asked before all are forgotten

## Rules
- One hand on the keys is enough: what is typed finds, the arrows choose, Tab shows one kind alone,
  Enter copies again and closes. Nothing has to be clicked, and everything can be.
- The newest is at the top and chosen as it opens. One that is chosen stays chosen as others come.
- It looks like pulse and files: no boxes, no solid ground, what is chosen stands on a line with light
  on it (`desk::sketch`), and nothing jumps (`desk::glide`).
- That line goes on: from the chosen row through the gap and up below the title of what is shown of
  it. `list` draws it to its edge (`Sketch::lead`) and `whole` from there (`Sketch::led`), so that no
  joint shows. In dots, and below each other, there is none.
- The chosen copy is the largest thing there is. Code has its colours and the numbers of its lines, a
  link stands taken apart above what it is, files below their folder, and a number or a colour in
  figures as pulse has them (`Sketch::figures`).
- Who a link asks is what stands after an `@`, never what stands before it.
- Kinds are told apart as in files: by sign, and by colour, of which each accent in use has some.
- What is older than an hour or a day stands below a line that says so, which nobody can choose.
- A picture can be drawn on: `shots`, installed beside it, takes over the window (Ctrl+E).
- A copy that is a colour or a picture is shown as one. Each begins with a sign, and that of a plain
  text is faint: it only says where the next one begins.
- A row that is known only by its beginning still says how long it is.
- Each text is gone through once for what is typed (`Shelf::seek`), and never for a frame.
- Decoding and making small is not done on the main thread.
- Tests have a keeper of their own in memory: none asks the real one.

## Rust
- Edition 2024, no warnings, `make check` green, rustfmt decides the layout, no unsafe.
- Dependencies: std, `desk`, `qxtui`. Any other needs the user's yes.
- Comments say why, never what.
