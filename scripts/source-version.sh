#!/bin/sh
# The version of a program built from this repo, as its --version says it
# after its name: the last commit that touched what it is built from, and
# while that differs from it, "-dirty." and a sum of how. "unknown" without
# git or history.
#   source-version.sh NAME            the version of xic, xiq or one of
#                                     files, pulse, copies and shots
#   source-version.sh NAME --paths    what it is built from, a line each,
#                                     from the repo: its build script watches
#                                     these, so a build says what this does
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd -P)
name=${1-}
wanted=${2-}
case $name in
xic)
    set -- xic/build.rs xic/Cargo.toml xic/Cargo.lock xic/.cargo xic/src \
        xic/clip xic/layout xic/png xic/wire xic/dbus xic/pipewire xic/protocols xic/keymaps
    ;;
xiq)
    # xiq generates its side of xic's protocols from them, speaks to PipeWire
    # as xic does, and shows its
    # shortcuts and what a key can do.
    set -- xiq/build.rs xiq/Cargo.toml xiq/Cargo.lock xiq/.cargo xiq/src xic/protocols \
        xic/pipewire xic/shortcuts.txt xic/actions.txt
    ;;
files | pulse | copies | shots)
    # all are built with desk
    set -- scripts/app-version.rs "$1/Cargo.toml" "$1/Cargo.lock" "$1/.cargo" "$1/src" \
        desk/Cargo.toml desk/src
    # and the pictures it saves are packed as xic's are
    [ "$name" != shots ] || set -- "$@" xic/png
    ;;
*)
    echo "usage: source-version.sh xic|xiq|files|pulse|copies|shots [--paths]" >&2
    exit 2
    ;;
esac
cd "$repo"
if [ "$wanted" = --paths ]; then
    printf '%s\n' "$@"
    exit 0
fi
commit=$(git log -1 --format=%h --abbrev=12 -- "$@" 2>/dev/null) || commit=
if [ -z "$commit" ]; then
    echo unknown
    exit 0
fi
if [ -z "$(git status --porcelain --untracked-files=all -- "$@")" ]; then
    echo "$commit"
    exit 0
fi
sum=$({
    git diff HEAD --binary -- "$@"
    git ls-files -z --others --exclude-standard -- "$@" | xargs -0 -r sha1sum --
} | git hash-object --stdin | cut -c1-8)
echo "$commit-dirty.$sum"
