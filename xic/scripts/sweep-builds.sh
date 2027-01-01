#!/usr/bin/env bash
# Keeps the build directories (~/.cache/NAME/build for xic, xiq, files, pulse,
# copies and shots, one per checkout, up to tens of gigabytes each: .cargo/config.toml)
# from filling the disk. Run by check.sh.
#   sweep-builds.sh [--dry-run]
# A directory is kept while it belongs to a checkout that is there: a git
# worktree of this repository, or whatever checkout wrote its path into it
# (each run of this does, for its own). One whose checkout is gone is deleted.
# One nobody can be named for is deleted once idle XIC_BUILD_IDLE_HOURS (24),
# or sooner, the longest idle first, while all of them take more than
# XIC_BUILD_CAP_GB (60). Nothing being built in is touched, and nothing of
# another live checkout, however large. This checkout's own is trimmed past
# XIC_BUILD_OWN_CAP_GB (10): its incremental caches, then its dev build. With
# under XIC_BUILD_FREE_GB (30) free on the disk, its incremental caches go
# whatever their size.
set -euo pipefail

dry=
case ${1:-} in
    "") ;;
    -n | --dry-run) dry=1 ;;
    *)
        echo "usage: sweep-builds.sh [--dry-run]" >&2
        exit 2
        ;;
esac
idle_hours=${XIC_BUILD_IDLE_HOURS:-24}
cap=$((${XIC_BUILD_CAP_GB:-60} * 1024 * 1024))
own_cap=$((${XIC_BUILD_OWN_CAP_GB:-10} * 1024 * 1024))
free_floor=$((${XIC_BUILD_FREE_GB:-30} * 1024 * 1024))
here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)

# Where cargo puts what the checkout whose workspace is $1 builds.
build_dir() {
    local found
    found=$(cd "$1" && cargo metadata --format-version 1 --no-deps --offline 2>/dev/null |
        sed -n 's/.*"build_directory":"\([^"]*\)".*/\1/p') || return 1
    [[ -n $found ]] && realpath -m -- "$found"
}

own=$(build_dir "$here") || {
    echo "sweep: cargo does not say where this checkout builds: nothing done"
    exit 0
}
root=${own%/*/*}
if [[ $root != */xic/build ]]; then
    echo "sweep: $own is not in a xic/build directory: nothing done"
    exit 0
fi
caches=${root%/xic/build}

# Names workspace $2 in build directory $1, so that it is known by it.
name_it() {
    [[ -n $dry ]] && return
    mkdir -p "$1"
    printf '%s\n' "$2" >"$1/checkout"
}

name_it "$own" "$here"
declare -A live=(["$own"]=$here)
owns=("$own")
for other in xiq files pulse copies shots; do
    workspace=${here%/*}/$other
    if [[ -f $workspace/Cargo.toml ]] && found=$(build_dir "$workspace") &&
        [[ $found == "$caches/$other/build"/??/* ]]; then
        name_it "$found" "$workspace"
        live[$found]=$workspace
        owns+=("$found")
    fi
done
unasked=
while IFS= read -r tree; do
    for workspace in "$tree"/{xic,xiq,files,pulse,copies,shots}; do
        [[ -f $workspace/Cargo.toml ]] || continue
        if found=$(build_dir "$workspace"); then
            live[$found]=$workspace
        else
            unasked=$workspace
        fi
    done
done < <(git -C "$here" worktree list --porcelain | sed -n 's/^worktree //p')

# Whether a cargo holds a lock in build directory $1.
busy() {
    local lock
    for lock in "$1"/.cargo-lock "$1"/*/.cargo-build-lock "$1"/*/.cargo-lock; do
        if [[ -e $lock ]] && ! flock -n "$lock" true; then
            return 0
        fi
    done
    return 1
}

# Another sweep may delete what we are looking at: then it weighs nothing.
kib() {
    local found
    found=$(du -sk -- "$1" 2>/dev/null | cut -f1) || true
    echo "${found:-0}"
}

gib() {
    awk -v k="$1" 'BEGIN { printf "%.1f GiB", k / 1048576 }'
}

say() {
    printf '%-12s %10s  %s  (%s)\n' "$1" "$(gib "$2")" "$3" "$4"
}

remove() {
    local verb=delete
    [[ -z $dry ]] || verb="would delete"
    say "$verb" "$2" "$1" "$3"
    if [[ -z $dry ]]; then
        rm -rf -- "$1"
        rmdir -- "${1%/*}" 2>/dev/null || true
    fi
}

now=$(date +%s)
total=0
# Those nobody can be named for, kept unless there is no room: "used size dir".
spare=()
for dir in "$caches"/{xic,xiq,files,pulse,copies,shots}/build/??/*; do
    [[ -d $dir && ! -L $dir ]] || continue
    size=$(kib "$dir")
    owner=${live[$dir]:-}
    gone=
    if [[ -z $owner && -f $dir/checkout ]]; then
        named=$(<"$dir/checkout") || continue
        # Gone is the checkout's folder: one standing at a commit without
        # this workspace is still there.
        if [[ -d ${named%/*} ]]; then
            owner=$named
        else
            gone=$named
        fi
    fi
    if [[ -n $owner ]]; then
        say keep "$size" "$dir" "$owner"
    elif busy "$dir"; then
        say keep "$size" "$dir" "being built in"
    elif [[ -n $gone ]]; then
        remove "$dir" "$size" "its checkout is gone: $gone"
        continue
    elif [[ -n $unasked ]]; then
        say keep "$size" "$dir" "cargo would not say where $unasked builds"
    else
        used=$(find "$dir" -maxdepth 3 -printf '%T@\n' 2>/dev/null | sort -n | tail -n 1) || true
        [[ -n $used ]] || continue
        hours=$(((now - ${used%.*}) / 3600))
        if ((hours >= idle_hours)); then
            remove "$dir" "$size" "no checkout, idle $hours h"
            continue
        fi
        say keep "$size" "$dir" "no checkout known, used $hours h ago"
        spare+=("${used%.*} $size $dir")
    fi
    total=$((total + size))
done

if ((total > cap && ${#spare[@]} > 0)); then
    while read -r _ size dir; do
        ((total > cap)) || break
        remove "$dir" "$size" "no checkout known, and over the cap"
        total=$((total - size))
    done < <(printf '%s\n' "${spare[@]}" | sort -n)
fi

# This checkout's own, which nobody else builds in.
trim() {
    local what=$1 why=$2 size
    [[ -d $what ]] || return 0
    size=$(kib "$what")
    remove "$what" "$size" "$why"
    own_size=$((own_size - size))
    total=$((total - size))
}

# Whether the disk under $1 has less room left than it should.
low_on_room() {
    local free
    free=$(df -Pk -- "$1" 2>/dev/null | awk 'NR == 2 { print $4 }') || return 1
    [[ -n $free ]] && ((free < free_floor))
}

for dir in "${owns[@]}"; do
    [[ -d $dir ]] || continue
    own_size=$(kib "$dir")
    if ((own_size > own_cap)); then
        why="this checkout's own is over its cap"
    elif low_on_room "$dir"; then
        why="the disk is low on room"
    else
        continue
    fi
    busy "$dir" && continue
    for incremental in "$dir"/*/incremental; do
        trim "$incremental" "$why"
    done
    ((own_size <= own_cap)) || trim "$dir/debug" "$why"
done

printf 'sweep: %s in %s/{xic,xiq,files,pulse,copies,shots}/build\n' "$(gib "$total")" "$caches"
if ((total > cap)); then
    echo "sweep: still over $(gib "$cap"), all of it belonging to checkouts that are there"
fi
