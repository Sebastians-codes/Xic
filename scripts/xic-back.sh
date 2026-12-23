#!/bin/sh
# The way back from a new xic and xiq to the pair used before them. Works from
# a text terminal, stops and starts nothing: the next login has the old pair.
#   xic-back.sh                  put the kept pair back into ~/.local/bin; fedup
#       sync then leaves them alone until their sources change again
#   xic-back.sh --keep           keep the installed pair as xic.before and
#       xiq.before, each if it is what the running session was started with:
#       one installed over since, and never tried, is not worth going back to.
#       install-built.sh asks for it before it installs either. Notes the
#       sources of both as tried: also if only one of them gets in
#   xic-back.sh --held           succeeds if the sources, of both, are the ones
#       gone back from: those last tried, whatever they had become since. A
#       change to either lets both be installed again. A build that failed
#       before going back is not tried again until then either
set -eu
scripts=$(cd "$(dirname "$0")" && pwd -P)
bin=$HOME/.local/bin
state=${XDG_STATE_HOME:-$HOME/.local/state}/xic
held=$state/gone-back-from
tried=$state/tried

version() {
    "$1" --version 2>/dev/null || true
}

# What an install would build now.
sources() {
    for name in xic xiq; do
        echo "$name $(sh "$scripts/source-version.sh" "$name")"
    done
}

# put FROM TO: whole or not at all, also over a program that runs.
put() {
    cp "$1" "$2.new"
    mv -f "$2.new" "$2"
}

# What the session's log says NAME was as it started; nothing if none runs.
started() {
    pgrep -u "$(id -u)" -f "^$bin/xic --backend tty" >/dev/null || return 0
    log=$(ls -1 "$state"/session-*.log 2>/dev/null | tail -n 1)
    [ -z "$log" ] || sed -n "s/^\(\[info\] xic: \)\{0,1\}\($1 [0-9a-f]\{12\}[^ ]*\)\$/\2/p" "$log" | head -n 1
}

case ${1-} in
--keep)
    for name in xic xiq; do
        [ -x "$bin/$name" ] || continue
        running=$(started "$name")
        if [ -n "$running" ]; then
            [ "$(version "$bin/$name")" = "$running" ] || continue
        elif [ -e "$bin/$name.before" ]; then
            continue
        fi
        put "$bin/$name" "$bin/$name.before"
    done
    mkdir -p "$state"
    sources >"$tried"
    ;;
--held)
    [ -e "$held" ] && [ "$(sources)" = "$(cat "$held")" ]
    ;;
'')
    for name in xic xiq; do
        [ -x "$bin/$name.before" ] || {
            echo "xic-back.sh: there is no $bin/$name.before to go back to" >&2
            exit 1
        }
    done
    mkdir -p "$state"
    # A pair kept by hand was tried by no install.
    [ ! -e "$tried" ] || cp "$tried" "$held"
    for name in xic xiq; do
        put "$bin/$name.before" "$bin/$name"
        echo "Back to $(version "$bin/$name")."
    done
    echo "The next login starts them; nothing was stopped."
    # A copy has no capability. xic runs without it too.
    sh "$scripts/xic-cap.sh" ||
        echo "xic has no CAP_SYS_NICE, so games may stutter more; run this again to give it." >&2
    ;;
*)
    echo "usage: xic-back.sh [--keep | --held]" >&2
    exit 2
    ;;
esac
