#!/bin/sh
# Builds xic or xiq from this repo and installs it into ~/.local/bin; a fedup
# hook runs it when its --check says there is something to do.
#   install-built.sh xic|xiq            build and install; xic is then given
#       CAP_SYS_NICE (xic-cap.sh, sudo). In one step, as installing replaces
#       the file and fedup asks every hook's condition before it runs any
#   install-built.sh xic|xiq --check    succeeds if there is nothing to do:
#       the installed binary reports this source's version (and xic has its
#       capability), or cargo does not work yet (a fresh rustup has no
#       toolchain): then it is skipped, not failed. Nor is there anything to
#       do for sources the user went back from (xic-back.sh)
# The pair in use until now is kept beside it, for xic-back.sh. Nothing running
# is touched: the new ones start with the next login.
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd -P)
PATH=$HOME/.cargo/bin:$PATH
name=${1-}
case $name in
xic | xiq) ;;
*)
    echo "usage: install-built.sh xic|xiq [--check]" >&2
    exit 2
    ;;
esac
installed=$HOME/.local/bin/$name
if [ "${2-}" = --check ]; then
    cargo --version >/dev/null 2>&1 || exit 0
    [ -x "$installed" ] || exit 1
    ! sh "$repo/scripts/xic-back.sh" --held "$name" || exit 0
    wanted="$name $(sh "$repo/scripts/source-version.sh" "$name")"
    [ "$("$installed" --version 2>/dev/null)" = "$wanted" ] || exit 1
    [ "$name" != xic ] || sh "$repo/scripts/xic-cap.sh" --check
    exit
fi
sh "$repo/scripts/xic-back.sh" --keep
version=$(sh "$repo/scripts/source-version.sh" "$name")
# From its own directory, where its .cargo/config.toml says where to build.
cd "$repo/$name"
cargo install --path . --bin "$name" --root "$HOME/.local" --locked
# For xic-back.sh, which goes back from it.
state=${XDG_STATE_HOME:-$HOME/.local/state}/xic
mkdir -p "$state"
echo "$version" >"$state/installed-$name"
[ "$name" != xic ] || sh "$repo/scripts/xic-cap.sh"
