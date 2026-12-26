# xic and xiq

A Wayland desktop in two programs, written in Rust.

- **xic** is the compositor: windows in columns on a strip that scrolls
  sideways, ten fixed workspaces, rounded corners and blur. It is built with
  games in mind (variable refresh rate, tearing, direct scanout) and can save
  the last seconds of one as a clip, record the screen and share it.
- **xiq** is the shell: bar, launcher, notifications, lock screen, wallpapers
  and settings. It runs on niri and Hyprland too.

> **Early days for anyone but its author.** The keyboard is US and Swedish
> only, workspaces 6 to 10 are meant for the author's second monitor (yours
> take them in), and there is no entry for a login screen yet. Most of what is
> not in the settings is in `xic/src/config.rs` and `xiq/src/config.rs`: change
> it and install again.

## What you need

| | |
|---|---|
| To build | Rust ([rustup](https://rustup.rs)), git, pkg-config, and the development files of D-Bus and libxkbcommon |
| On Arch | `dbus libxkbcommon pkgconf` |
| On Fedora | `dbus-devel libxkbcommon-devel pkgconf` |
| On Ubuntu | `libdbus-1-dev libxkbcommon-dev pkg-config` |
| To run | systemd, a Vulkan driver, PipeWire with WirePlumber |
| For X11 programs | `xwayland-satellite` |
| For file choosers in apps | `xdg-desktop-portal` and `xdg-desktop-portal-gtk` |
| Used if there | `ghostty` or `foot` (terminal), `brightnessctl`, `ffmpeg` (editing clips), `niri` (started if xic fails) |

## Install and update

    git clone https://codeberg.org/pmp/xic.git
    cd xic
    sh install.sh

Run it as yourself. It builds both programs into `~/.local/bin`, links the
session's files into your home, and asks for sudo for two things: the lock
screen's PAM service, and the right to raise xic's own priority
(`CAP_SYS_NICE`). Keep the folder: the session starts from it.

To update, run `git pull` and `sh install.sh` again; it builds only what
changed. A session that is running is not touched, so log out and in for the new
one. If that one is no good, this puts the pair you had before back:

    sh scripts/xic-back.sh

## Start it

**In a window**, to have a look without leaving your desktop:

    XIC_NESTED_MOD=alt ~/.local/bin/xic

Alt then stands in for Super, which your own desktop keeps for itself.

**As your session**, logged in on a text terminal (Ctrl+Alt+F3):

    sh scripts/xic-session.sh

It starts locked; your password unlocks it. If xic fails, niri starts instead,
if you have it. Logs are in `~/.local/state/xic/`.

## Keys

| Keys | |
|---|---|
| Super+Return | terminal |
| Super+Backspace | launcher; the settings are in there too |
| Super+Q | close the window |
| Super+H/J/K/L or arrows | move the focus |
| Super+Shift+H/J/K/L | move the window |
| Super+1 to 0 | go to a workspace; with Shift, take the window along |
| Super+R, Super+- and Super+= | width of the column |
| Super+F, Super+Shift+F | full width, fullscreen |
| Super+V | float the window, or put it back |
| Super+Tab, Alt+Tab | overview, switch windows |
| Super+Space | next keyboard layout |
| Print, Super+Shift+R | screenshot, record |
| Super+Ctrl+L, Super+Escape | lock, power menu |
| Ctrl+Alt+Backspace | leave xic at once |

All of them are in [xic/SPEC.md](xic/SPEC.md).

## In this repo

| | |
|---|---|
| `xic/`, `xiq/` | the two programs, each built by itself, with its checks in `scripts/check.sh` |
| `install.sh` | installs and updates both |
| `scripts/` | what it is made of, the login session, the way back |
| `session/`, `pam/` | systemd units, desktop portals, the lock screen's PAM service |

Working on it: [xic/CLAUDE.md](xic/CLAUDE.md) has the rules,
[xic/PLAN.md](xic/PLAN.md) how xic is built up and
[xiq/ARCHITECTURE.md](xiq/ARCHITECTURE.md) how xiq is.
