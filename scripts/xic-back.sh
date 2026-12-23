#!/bin/sh
# The way back from a new xic and xiq to the pair used before them. Works from
# a text terminal, stops and starts nothing: the next login has the old pair.
#   xic-back.sh                  put the kept pair back into ~/.local/bin; fedup
#       sync then leaves them alone until their sources change again
#   xic-back.sh --keep           keep the installed pair as xic.before and
#       xiq.before, if both are what the running session runs: one installed
#       over since, and never tried, is not worth going back to. With no
#       session, or if what it runs cannot be told (which is said), a pair
#       kept before stays, and only without one is the installed pair kept.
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

# The user's session: not a xic nested in it, nor one from elsewhere.
session() {
    pgrep -u "$(id -u)" -f "^$bin/xic --backend tty\$" || true
}

# What the xic with this PID is. A binary with a capability is not shown to its
# user; then what the session's log says. That line is whole: xic writes it
# before it starts any program that writes there too.
xic_running() {
    says=$(version "/proc/$1/exe")
    log=$(ls -1 "$state"/session-*.log 2>/dev/null | tail -n 1)
    if [ -z "$says" ] && [ -n "$log" ]; then
        says=$(sed -n 's/^\[info\] xic: \(xic [0-9a-f]\{12\}[^ ]*\)$/\1/p' "$log" | head -n 1)
    fi
    echo "$says"
}

# What the bar of that xic is, from its own binary, replaced since or not. Not
# from the log: xiq writes a line in pieces, and xic's can come between.
xiq_running() {
    version "/proc/$(pgrep -P "$1" -f "^$bin/xiq\$")/exe"
}

case ${1-} in
--keep)
    kept=
    [ ! -x "$bin/xic.before" ] || [ ! -x "$bin/xiq.before" ] || kept=yes
    session=$(session)
    xic='' xiq='' unknown=''
    case $session in
    '') ;;
    *[!0-9]*) unknown='xic and xiq' ;;
    *)
        xic=$(xic_running "$session")
        xiq=$(xiq_running "$session")
        [ -n "$xiq" ] || unknown=xiq
        [ -n "$xic" ] || unknown="xic${unknown:+ and xiq}"
        ;;
    esac
    if [ -n "$session" ] && [ -z "$unknown" ]; then
        keep=
        [ "$(version "$bin/xic")" != "$xic" ] || [ "$(version "$bin/xiq")" != "$xiq" ] || keep=yes
    else
        keep=yes
        [ -z "$kept" ] || keep=
    fi
    if [ -n "$keep" ]; then
        for name in xic xiq; do
            [ ! -x "$bin/$name" ] || put "$bin/$name" "$bin/$name.before"
        done
    fi
    [ -z "$unknown" ] || {
        echo "xic-back.sh: cannot tell which $unknown the session runs; going back would give" \
            "$(version "$bin/xic.before") and $(version "$bin/xiq.before")" >&2
    }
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
