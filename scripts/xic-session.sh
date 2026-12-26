#!/bin/sh
# The login session in xic, started by the login shell on a text terminal (for
# its author by fedup's ~/.zprofile, on tty1): xic on this terminal, covered and
# locked from the start, its log in a file. Should it end with an error, killed
# or not, at any time, niri is started instead, and so it is after any end
# within the first seconds: a broken xic never leaves a dead login, nor one
# logging in over and over. Only a clean quit later, or a switch picked on its
# boot lock, ends the login.
#   XIC_BINARY=PATH       default ~/.local/bin/xic
#   XIC_FAIL_SECONDS=N    how soon even a clean end is a failure, default 10
set -u
state=${XDG_STATE_HOME:-$HOME/.local/state}/xic
mkdir -p "$state"
log=$state/session-$(date +%Y%m%d-%H%M%S).log
# The last twenty are enough.
ls -1 "$state"/session-*.log 2>/dev/null | head -n -19 | xargs -r rm -f --
xic=${XIC_BINARY:-$HOME/.local/bin/xic}
soon=${XIC_FAIL_SECONDS:-10}

niri_instead() {
    echo "xic-session.sh: $1; starting niri" >>"$log"
    # -l: this is a login shell already. Without it niri-session runs itself
    # anew through one, which would start this again.
    exec niri-session -l >/dev/null 2>&1
}

[ -x "$xic" ] || niri_instead "there is no $xic"
# Covered with nothing to unlock it would be a dead login too.
[ -x "${XIC_XIQ:-$HOME/.local/bin/xiq}" ] || niri_instead "there is no xiq to lock with"

# Once xic serves, systemd and D-Bus learn of the session; the mark says they
# did, so that it is taken back after. They are told by a script that may
# outlive xic: it acts only while `live` is there, holding a lock on it.
environment=$(dirname "$0")/xic-environment.sh
mark=$log.ready
live=$log.live
rm -f "$mark"
: >"$live"
started=$(date +%s)
env -u WAYLAND_DISPLAY -u DISPLAY XIC_LOCK_AT_START=1 XDG_SESSION_TYPE=wayland \
    XDG_CURRENT_DESKTOP=xic:GNOME RUST_BACKTRACE=1 \
    XIC_ON_READY="$environment" XIC_READY_MARK="$mark" XIC_LIVE="$live" \
    "$xic" --backend tty >>"$log" 2>&1
status=$?
lasted=$(($(date +%s) - started))
# From here on a ready script does nothing more; one at work finishes its step
# first, so that nothing of it comes after `end`.
[ -r "$live" ] && exec 9<"$live"
rm -f "$live"
# Does nothing where xic gave the terminal back itself.
"$xic" vt-restore >>"$log" 2>&1
flock -w 10 9 || echo "xic-session.sh: the ready script is still at work" >>"$log"
exec 9<&-
if [ -e "$mark" ]; then
    sh "$environment" end
    rm -f "$mark"
fi
echo "xic-session.sh: xic ended with status $status after $lasted s" >>"$log"
picked=$(cat "${XDG_STATE_HOME:-$HOME/.local/state}/xiq/session" 2>/dev/null)
case $status:$picked in
# A switch picked on its boot lock, which ends xic with SIGTERM, heeded or
# not (143): the next login starts what was picked.
0:niri | 0:hyprland | 143:niri | 143:hyprland) ;;
0:*) [ "$lasted" -ge "$soon" ] || niri_instead "xic ended after only $lasted s" ;;
*) niri_instead "xic failed" ;;
esac
exit 0
