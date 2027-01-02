#!/bin/sh
# Builds a program of this repo and installs it into ~/.local/bin; a fedup
# hook runs it when its --check says there is something to do.
#   install-built.sh NAME            build and install xic, xiq, files, pulse,
#       copies or shots. xic is then given CAP_SYS_NICE (xic-cap.sh, sudo); the
#       last four, which are programs for the terminal, get their place in the
#       launcher (NAME/assets). In one step, as installing
#       replaces the file and fedup asks every hook's condition before it runs any
#   install-built.sh NAME --check    succeeds if there is nothing to do:
#       the installed binary reports this source's version (and has what goes
#       with it), or cargo does not work yet (a fresh rustup has no
#       toolchain): then it is skipped, not failed. Nor is there anything to
#       do for sources of xic and xiq the user went back from (xic-back.sh)
# The xic and xiq in use until now are kept beside them, for xic-back.sh, and so
# is one of the others that came there some other way (NAME.before).
# Nothing running is touched: the new ones start with the next login.
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd -P)
PATH=$HOME/.cargo/bin:$PATH
name=${1-}
case $name in
xic | xiq | files | pulse | copies | shots) ;;
*)
    echo "usage: install-built.sh xic|xiq|files|pulse|copies|shots [--check]" >&2
    exit 2
    ;;
esac
installed=$HOME/.local/bin/$name
data=$HOME/.local/share
entry=$data/applications/$name.desktop
icon=$data/icons/hicolor/scalable/apps/$name.svg
# What kind its own files are, for the one that has some.
kind=$repo/$name/assets/$name.xml
kinds=$data/mime/packages/xic-$name.xml

# The launcher's entry for it: with the whole path, as not every desktop's
# session has ~/.local/bin on its PATH.
entry_text() {
    sed "s|@BIN@|$installed|" "$repo/$name/assets/$name.desktop"
}

# Whether the entry there is somebody's own, which runs another program.
entry_kept() {
    [ -e "$entry" ] && ! grep -q "^Exec=$installed\( .*\)\{0,1\}\$" "$entry"
}

shown() {
    { entry_kept || [ "$(entry_text)" = "$(cat "$entry" 2>/dev/null)" ]; } &&
        cmp -s "$repo/$name/assets/$name.svg" "$icon" &&
        { [ ! -e "$kind" ] || cmp -s "$kind" "$kinds"; }
}

show() {
    mkdir -p "${entry%/*}" "${icon%/*}"
    if entry_kept; then
        echo "$entry: there already and not this repo's, so it stays"
    else
        entry_text >"$entry.new"
        mv -f "$entry.new" "$entry"
    fi
    cp "$repo/$name/assets/$name.svg" "$icon"
    if [ -e "$kind" ]; then
        mkdir -p "${kinds%/*}"
        cp "$kind" "$kinds"
        ! command -v update-mime-database >/dev/null || update-mime-database "$data/mime" || true
    fi
    # Caches that are not there are not missed.
    ! command -v update-desktop-database >/dev/null || update-desktop-database -q "${entry%/*}" || true
    ! command -v gtk-update-icon-cache >/dev/null || gtk-update-icon-cache -qtf "$data/icons/hicolor" || true
}

if [ "${2-}" = --check ]; then
    cargo --version >/dev/null 2>&1 || exit 0
    [ -x "$installed" ] || exit 1
    case $name in
    xic | xiq) ! sh "$repo/scripts/xic-back.sh" --held || exit 0 ;;
    esac
    wanted="$name $(sh "$repo/scripts/source-version.sh" "$name")"
    [ "$("$installed" --version 2>/dev/null)" = "$wanted" ] || exit 1
    case $name in
    xic) sh "$repo/scripts/xic-cap.sh" --check ;;
    xiq) ;;
    *) shown ;;
    esac
    exit
fi
case $name in
xic | xiq) sh "$repo/scripts/xic-back.sh" --keep ;;
esac
# cargo replaces what it did not put there itself only when it is told to:
# files was copied there by a repo of its own before it came into this one.
force=
if [ -e "$installed" ] && ! grep -qs "^\"$name " "$HOME/.local/.crates.toml"; then
    force=--force
    case $name in
    xic | xiq) ;;
    *)
        cp -pf "$installed" "$installed.before"
        echo "$name: what was there is kept as $installed.before"
        ;;
    esac
fi
# From its own directory, where its .cargo/config.toml says where to build.
cd "$repo/$name"
cargo install --path . --bin "$name" --root "$HOME/.local" --locked $force
case $name in
xic) sh "$repo/scripts/xic-cap.sh" ;;
xiq) ;;
*) show ;;
esac
