# xic and xiq

A Wayland desktop in six programs, written in Rust.

- **xic** is the compositor: windows in columns on a strip that scrolls
  sideways, ten fixed workspaces, rounded corners and blur. It is built with
  games in mind (variable refresh rate, tearing, direct scanout) and can save
  the last seconds of one as a clip, record the screen and share it.
- **xiq** is the shell: bar, launcher, notifications, lock screen, wallpapers
  and settings. It runs on niri and Hyprland too.
- **pulse** is the resource manager: the machine as a heartbeat, the frames of
  the games that run, and the last day to look back at.
- **files** is the file manager. It shows pictures, videos and PDFs too, and can
  be chosen to open them (Settings, Default apps).
- **copies** has what you copied, texts and pictures, to copy it again.
- **shots** edits pictures: cut a screenshot, point at something and blur what is
  nobody's business, or work on a photo in layers, with masks, filters, curves, a
  healing brush and a magic wand, set it straight, and go on another day.

The last four are programs for the terminal, and start in the one you choose.

> **Early days for anyone but its author.** The keyboard starts as US and
> Swedish with Caps Lock as Escape (Settings, Keyboard has the others),
> and workspaces 6 to 10 are meant for the author's second monitor (yours
> take them in; Settings, Screens has them open on the screen you are on). Most of what is not in the settings is in `xic/src/config.rs`
> and `xiq/src/config.rs`: change it and install again.

## Install and update

You need Arch, or a distribution made from it (CachyOS, EndeavourOS), and git:

    git clone https://codeberg.org/pmp/xic.git
    cd xic
    sh install.sh

That is all: the installer has pacman get whatever is missing, Rust included,
and asks nothing but your password. On NVIDIA, have the card's
[driver](https://wiki.archlinux.org/title/NVIDIA) installed before.

Super+Return opens the terminal you choose in the settings, under Default apps;
until you do, that is [hyq](https://codeberg.org/pmp/hyq), ghostty, foot or
whichever is there. To have one of the three installed too (hyq is cloned
beside this folder and built), name it:

    sh install.sh --terminal hyq

Run it as yourself. It builds all four into `~/.local/bin`, links the
session's files into your home, and asks for sudo for four things: the
packages, the lock screen's PAM service, xic's entry on the login screen
(`/usr/share/wayland-sessions/xic.desktop`), and the right to raise xic's own
priority (`CAP_SYS_NICE`). Keep the folder: the session starts from it. If you
move it, run `sh install.sh` again.

To update, run `git pull` and `sh install.sh` again; it builds only what
changed. A session that is running is not touched, so log out and in for the new
one. If that one is no good, this puts the xic and xiq you had before back:

    sh scripts/xic-back.sh

What it installs, if it is not there yet:

| | |
|---|---|
| To build | `rustup` (unless there is a Rust already), `gcc`, `pkgconf`, `dbus`, `libxkbcommon` |
| Keyboard layouts | `libxkbcommon` again: its `xkbcli` makes the keymap of those you choose, from `xkeyboard-config`, which comes with it |
| To draw | `mesa`, `vulkan-icd-loader`, `vulkan-radeon` or `vulkan-intel` for your card, `noto-fonts`, `librsvg` (icons) |
| Sound | `pipewire`, `pipewire-audio`, `pipewire-pulse` and `pipewire-jack` (unless there is PulseAudio or JACK), `wireplumber`, `libpulse` |
| X11 programs, Steam among them | `xwayland-satellite` |
| Screen sharing, file choosers in apps | `xdg-desktop-portal-gtk` |
| To build hyq, with `--terminal hyq` | `make`, `clang`, `lld` |
| The rest | `ffmpeg` (editing clips, opening photos), `fd` (finding files in the launcher), `curl` (album covers), `libnotify`, `xdg-utils`, `xdg-terminal-exec` (GTK apps open the terminal you chose), `brightnessctl` (laptops) |

To do without some of it, get the others yourself and run
`sh install.sh --no-packages`.

## Start it

**In a window**, to have a look without leaving your desktop:

    XIC_NESTED_MOD=alt ~/.local/bin/xic

Alt then stands in for Super, which your own desktop keeps for itself.

**As your session**: log out, and pick xic on the login screen, where you would
pick Plasma or GNOME (SDDM, Plasma's, GNOME's and COSMIC's own show it). Your
password there opens the keyring or KDE's wallet too, as it does for them. Not
so on COSMIC's: it goes by `/etc/pam.d/login`, which opens a keyring only once
you [add that to it](https://wiki.archlinux.org/title/GNOME/Keyring).

Without a login screen, log in on a text terminal (Ctrl+Alt+F3) and run

    sh scripts/xic-session.sh --unlocked

If xic fails you are back where you started it. Logs are in
`~/.local/state/xic/`.

## Keys

| Keys | |
|---|---|
| Super+Return | the terminal chosen in the settings, else hyq, ghostty or foot |
| Super alone, Super+Backspace, or the x at the left of the bar | launcher; the settings are in there too |
| Super+Q | close the window |
| Super+H/J/K/L or arrows | move the focus |
| Super+arrows where windows float | maximize, its own size again, left and right half |
| Super+Shift+H/J/K/L | move the window |
| Super+1 to 0 | go to a workspace; with Shift, take the column along |
| Super+R, Super+- and Super+= | width of the column |
| Super+F, Super+Shift+F | full width, fullscreen |
| Super+V | float the window, or put it back |
| Super+Tab, Alt+Tab | overview, switch windows |
| Super+Space | next keyboard layout |
| Print, Super+Shift+R | screenshot, record |
| Super+Ctrl+L, Super+Escape | lock, power menu |
| Super+C | copies, what you copied |
| Super+Shift+Escape | pulse, the resource manager |
| Ctrl+Alt+Backspace | leave xic at once |

The settings show all of them: press `?` there. They are also in
[xic/SPEC.md](xic/SPEC.md).

## In this repo

| | |
|---|---|
| `xic/`, `xiq/` | the compositor and its shell, each built by itself, with its checks in `scripts/check.sh` |
| `pulse/`, `files/`, `copies/`, `shots/` | the programs for the terminal, each built by itself, with its checks in `make check` |
| `desk/` | what programs for the terminal ask the desktop: its colours, and which monitor they are on |
| `install.sh` | installs and updates all six |
| `scripts/` | what it is made of, the login session, the way back |
| `session/`, `pam/` | the login screen's entry, systemd units, desktop portals, the lock screen's PAM service |

Working on it: [xic/CLAUDE.md](xic/CLAUDE.md) has the rules,
[xic/PLAN.md](xic/PLAN.md) how xic is built up and
[xiq/ARCHITECTURE.md](xiq/ARCHITECTURE.md) how xiq is.
