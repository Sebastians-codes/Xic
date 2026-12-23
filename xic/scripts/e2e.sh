#!/usr/bin/env bash
# The real-session check: xic nested in a headless KWin of its own, driven by
# real input, once with each renderer. It opens ghostty and foot with
# Mod+Return, types into them, moves focus, closes one, and looks at KWin's
# screenshots; with Vulkan it also runs glxgears through xwayland-satellite.
# Nothing appears on the current desktop. Takes under 3 minutes.
#   e2e.sh [vulkan] [cpu]    which renderers (default both)
# Needs kwin_wayland, dbus-run-session, ghostty, foot, xwayland-satellite,
# glxgears, grim, wl-clipboard and python with gi.
# Logs and screenshots stay in $XIC_E2E_DIR, or else in a folder of the run's
# own under ~/.cache/xic/e2e, deleted after a day.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
source scripts/lib.sh
leave_live_session

for tool in kwin_wayland dbus-run-session ghostty foot python3 xwayland-satellite glxgears grim wl-copy wl-paste; do
    command -v "$tool" >/dev/null || { echo "e2e: $tool is not installed" >&2; exit 2; }
done
python3 -I -c 'from gi.repository import Gio' 2>/dev/null ||
    { echo "e2e: python's gi module is not installed" >&2; exit 2; }

cargo build --release --bin xic
# XIC_E2E_XIC runs another build of xic, such as an older one to compare.
xic=${XIC_E2E_XIC:-$(target_dir)/release/xic}
keep=${XIC_E2E_DIR:-}
if [[ -n $keep ]]; then
    mkdir -p "$keep"
    rm -f "$keep"/*.log "$keep"/*.ppm
else
    keep=$(run_folder "$HOME/.cache/xic/e2e")
fi
# Short, because socket paths are limited, and never on the current session.
run=$(mktemp -d "${XDG_RUNTIME_DIR:?}/xic-e2e.XXXXXX")

# Everything of the run is in one process group, ended by its number. What left
# it (a terminal's shell starts a session of its own) carries the run's mark in
# its environment; the mark alone would miss kwin_wayland, whose environment
# cannot be read.
sweep() {
    local pass entry
    for pass in TERM KILL; do
        for entry in /proc/[0-9]*; do
            if grep -qzxF "XIC_E2E=$run" "$entry/environ" 2>/dev/null; then
                kill "-$pass" "${entry#/proc/}" 2>/dev/null || true
            fi
        done
        sleep 0.3
    done
}
trap 'end_group; sweep; rm -rf "$run" 2>/dev/null || true' EXIT
trap 'exit 130' INT TERM

mkdir -m 700 "$run/rt"
mkdir "$run/home" "$run/config" "$run/cache" "$run/bin"
# A bus without services: nothing of the desktop's is started for the run.
cat >"$run/bus.conf" <<BUS
<busconfig>
  <type>session</type>
  <listen>unix:dir=$run/rt</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
BUS

status=0
in_group "${XIC_E2E_LIMIT:-170}" \
    env -u DISPLAY -u WAYLAND_DISPLAY -u NIRI_SOCKET -u XIC_NESTED_MOD -u XIC_RECORD \
    XIC_E2E="$run" HOME="$run/home" XDG_RUNTIME_DIR="$run/rt" \
    XDG_CONFIG_HOME="$run/config" XDG_CACHE_HOME="$run/cache" SHELL=/bin/sh \
    dbus-run-session --config-file="$run/bus.conf" -- \
    python3 -I "$PWD/scripts/${XIC_E2E_DRIVER:-e2e.py}" "$xic" "$run" "$keep" "$@" || status=$?
((status == 124)) && echo "e2e: FAIL, did not finish in time"
exit "$status"
