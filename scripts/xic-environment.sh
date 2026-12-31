#!/bin/sh
# Makes a xic session a desktop session, and unmakes it.
#   ready  run by xic once it serves clients (XIC_ON_READY): tells systemd's
#          user manager and D-Bus activation where the session's display is,
#          and starts xic-session.target, which brings
#          graphical-session.target, the polkit agent and the XDG autostarts.
#          KDE's wallet, which the login screen has opened with the password,
#          waits to be told of the session, and only Plasma does it by itself.
#   end    run by xic-session.sh after xic ended: stops all of that.
# A nested xic (XIC_NESTED) leaves the host's session alone; with
# XIC_NESTED_BUS=1, saying its D-Bus session bus is its own (dbus-run-session),
# that bus is told, and never systemd.
#   XIC_READY_MARK=FILE  written before the session is told: `end` is due
#   XIC_LIVE=FILE        there while xic runs; `ready` locks it, and goes no
#                        further once it is gone
#   XIC_WALLET=PROGRAM   what tells the wallet, default kwallet-pam's
set -u
state=${XDG_STATE_HOME:-$HOME/.local/state}/xic
mkdir -p "$state"
exec >>"$state/environment.log" 2>&1

# What programs need to find the session, and each other.
names=
for name in WAYLAND_DISPLAY XDG_CURRENT_DESKTOP XDG_SESSION_TYPE DISPLAY XIC_SOCKET PATH; do
    eval "value=\${$name:-}"
    [ -z "$value" ] || names="$names $name"
done

# Whether the xic that asked is still there.
live() {
    [ -z "${XIC_LIVE:-}" ] || [ -e "$XIC_LIVE" ]
}

case ${1:-} in
ready)
    [ -n "${WAYLAND_DISPLAY:-}" ] || exit 0
    if [ -n "${XIC_NESTED:-}" ]; then
        [ -n "${XIC_NESTED_BUS:-}" ] || exit 0
        # shellcheck disable=SC2086
        exec dbus-update-activation-environment $names
    fi
    # xic-session.sh waits for this lock before it takes the session back.
    if [ -n "${XIC_LIVE:-}" ]; then
        live || exit 0
        exec 9<"$XIC_LIVE"
        flock 9
        live || exit 0
    fi
    # The units as they are on disk now, and the autostarts anew.
    systemctl --user daemon-reload
    systemctl --user reset-failed
    live || exit 0
    [ -z "${XIC_READY_MARK:-}" ] || : >"$XIC_READY_MARK"
    # shellcheck disable=SC2086
    dbus-update-activation-environment --systemd $names
    live || exit 0
    wallet=${XIC_WALLET:-/usr/lib/pam_kwallet_init}
    if [ -n "${PAM_KWALLET5_LOGIN:-}" ] && [ -x "$wallet" ]; then
        "$wallet" 9<&- &
    fi
    # Not waited for, so that the lock is soon free; `end` replaces the job.
    systemctl --user start --no-block xic-session.target
    ;;
end)
    systemctl --user start --job-mode=replace-irreversibly xic-shutdown.target
    systemctl --user unset-environment WAYLAND_DISPLAY DISPLAY XDG_CURRENT_DESKTOP \
        XDG_SESSION_TYPE XIC_SOCKET PATH
    ;;
*)
    echo "usage: xic-environment.sh ready|end"
    exit 2
    ;;
esac
