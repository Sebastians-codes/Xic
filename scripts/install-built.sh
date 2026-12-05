#!/bin/sh
# Builds xic or xiq from this repo and installs it into ~/.local/bin; a fedup
# hook runs it when its --check says the installed one is not this source's.
#   install-built.sh xic|xiq            build and install
#   install-built.sh xic|xiq --check    succeeds if there is nothing to do:
#       the installed binary reports this source's version, or cargo does not
#       work yet (a fresh rustup has no toolchain): then it is skipped, not
#       failed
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
    wanted="$name $(sh "$repo/scripts/source-version.sh" "$name")"
    [ "$("$installed" --version 2>/dev/null)" = "$wanted" ]
    exit
fi
# From its own directory, where its .cargo/config.toml says where to build.
cd "$repo/$name"
exec cargo install --path . --bin "$name" --root "$HOME/.local" --locked
