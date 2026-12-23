#!/bin/sh
# The way back from a new xic and xiq to the pair used before them. Works from
# a text terminal, stops and starts nothing: the next login has the old pair.
#   xic-back.sh                  put the kept pair back into ~/.local/bin; fedup
#       sync then leaves them alone until their sources change again
#   xic-back.sh --keep           keep the installed pair as xic.before and
#       xiq.before, each if it is what the running session was started with:
#       one installed over since, and never tried, is not worth going back to.
#       install-built.sh asks for it before it installs either
#   xic-back.sh --held           succeeds if these sources, of both, are the ones
#       gone back from: those installed then, whatever they had become since
set -eu
scripts=$(cd "$(dirname "$0")" && pwd -P)
bin=$HOME/.local/bin
state=${XDG_STATE_HOME:-$HOME/.local/state}/xic
held=$state/gone-back-from

version() {
    "$1" --version 2>/dev/null || true
}

# What an install would build now.
sources() {
    for name in xic xiq; do
        echo "$name $(sh "$scripts/source-version.sh" "$name")"
    done
}

# What the installed ones were built from, as install-built.sh noted: a broken
# one cannot say, and the sources may have a fix by now. One installed before
# there were notes says it itself.
noted() {
    for name in xic xiq; do
        echo "$name $(cat "$state/installed-$name" 2>/dev/null || version "$bin/$name" | cut -d ' ' -f 2)"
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
    noted >"$held"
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
