# xic and xiq

- **xic** is a Wayland compositor with scrolling tiling, written from scratch in
  Rust. Its rules are in `xic/CLAUDE.md`, what it does in `xic/SPEC.md`, how it
  is built up in `xic/PLAN.md`.
- **xiq** is its shell: bar, launcher, dock, notifications, lock screen,
  settings. It runs on niri and Hyprland too. See `xiq/ARCHITECTURE.md`.

They are two cargo workspaces side by side, as xiq generates its side of xic's
protocols from `xic/protocols`.

| Folder | What it has |
|---|---|
| `xic/`, `xiq/` | the two programs, each with `scripts/check.sh` |
| `scripts/` | building and installing both, the login session, the way back |
| `session/` | the session's systemd units and its desktop portals |
| `pam/` | the lock screen's PAM service, for `/etc/pam.d` |

## Installing

    sh scripts/install-built.sh xiq
    sh scripts/install-built.sh xic

This builds what changed into `~/.local/bin` and gives xic `CAP_SYS_NICE` (with
sudo). The pair used until then is kept beside it; `sh scripts/xic-back.sh` puts
it back. Nothing that runs is touched: the next login has the new one. The files
of `session/` and `pam/` have to be put in place too. On the author's machines
fedup does all of that, from its own repository.

`scripts/xic-session.sh` is the login session on a text terminal: xic, locked
from the start, and niri if xic fails. An entry for a display manager and an
install for other machines are still to come.
