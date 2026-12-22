#!/usr/bin/env bash
# Profiles the running xic while a game is played: where its CPU time goes and
# which system calls it makes. Start it, then go back to the game: it waits
# until a fullscreen window has had the focus for 10 s (10 minutes at most),
# records 20 s and 5 s more. It only reads; the game and
# xic go on as they were.
#   sudo scripts/profile-game.sh
# sudo because xic has CAP_SYS_NICE, which keeps others from looking into it.
# Results go to ~/.cache/xic/profile of whoever called sudo, and to them.
set -euo pipefail
[[ $EUID == 0 && -n ${SUDO_USER:-} ]] || { echo "profile-game: run it with sudo" >&2; exit 1; }
command -v perf >/dev/null || { echo "profile-game: perf is not installed" >&2; exit 2; }
home=$(getent passwd "$SUDO_USER" | cut -d: -f6)
pid=$(pgrep -xo -u "$SUDO_USER" xic) || { echo "profile-game: xic is not running" >&2; exit 1; }
runtime=/run/user/$(id -u "$SUDO_USER")
# By a pattern: find would look at the portal's mount there, which root may not.
sockets=("$runtime"/xic-wayland-*.sock)
socket=${sockets[0]}
[[ -S $socket ]] || { echo "profile-game: xic has no control socket in $runtime" >&2; exit 1; }
out=$home/.cache/xic/profile
as_user() { sudo -u "$SUDO_USER" XDG_RUNTIME_DIR="$runtime" XIC_SOCKET="$socket" "$@"; }
as_user mkdir -p "$out"

# Whether the focused column of the focused workspace is fullscreen.
in_game() {
    as_user "$home/.local/bin/xic" dump |
        awk '/^workspace/ {on = /^workspace\*/} on && /^  column\*/ {found = /fullscreen/} END {exit !found}'
}

echo "profile-game: go back to the game; waiting for it"
held=0
for _ in $(seq 300); do
    if in_game; then held=$((held + 1)); else held=0; fi
    ((held < 5)) || break
    sleep 2
done
((held >= 5)) || { echo "profile-game: no game had the focus for long enough" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
perf record -q -F 1999 -g -p "$pid" -o "$work/perf.data" -- sleep 20
perf trace -s -p "$pid" -o "$work/syscalls.txt" -- sleep 5 || echo "profile-game: no system call counts"
in_game && echo "in the game to the end" >"$work/focus.txt" || echo "the game lost the focus" >"$work/focus.txt"
install -o "$SUDO_USER" -m 600 "$work"/* "$out/"
echo "profile-game: done, in $out"
