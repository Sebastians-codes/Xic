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
    item    one copy as it is shown: text, link, colour, files or picture, its line and its size. Pure
    shelf   the copies in their order, which of them have the words that are typed, and where each
            lies in the list. Pure
    picture a PNG made as large as its room, with round corners. Pure
    wrap    a text in rows. Pure
    words   how sizes and times are said. Pure
    app     the only part that draws or knows QxTui: the state, and what is told to it. In it:
            find    the line one types into, which always has the keys
            list    the copies, newest first
            whole   the chosen one, whole
            foot    what can be done, and what is asked before all are forgotten

## Rules
- One hand on the keys is enough: what is typed finds, the arrows choose, Enter copies again and
  closes. Nothing has to be clicked, and everything can be.
- The newest is at the top and chosen as it opens. One that is chosen stays chosen as others come.
- It looks like pulse and files: no boxes, no solid ground, what is chosen stands on a line with light
  on it (`desk::sketch`), and nothing jumps (`desk::glide`).
- A picture can be drawn on: `shots`, installed beside it, takes over the window (Ctrl+E).
- A copy that is a colour or a picture is shown as one. Signs are for what is not plain text.
- A row that is known only by its beginning still says how long it is.
- Decoding and making small is not done on the main thread.
- Tests have a keeper of their own in memory: none asks the real one.

## Rust
- Edition 2024, no warnings, `make check` green, rustfmt decides the layout, no unsafe.
- Dependencies: std, `desk`, `qxtui`. Any other needs the user's yes.
- Comments say why, never what.
