#!/usr/bin/env bash
# The checks every commit must pass (see CLAUDE.md). Stops at the first failure.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
repo=$(cd .. && pwd -P)

step() { printf '== %s\n' "$1"; }

# Old build directories first, so that what follows has room. Never fails the
# checks.
step "sweep build directories"
scripts/sweep-builds.sh || echo "the sweep failed"

step "format"
cargo fmt --all --check

step "clippy"
cargo clippy --workspace --all-targets --all-features -- -D warnings

step "no .rs file over 500 lines"
files=$(find . -name target -prune -o -name '*.rs' -print)
long=0
while IFS= read -r file; do
    lines=$(wc -l <"$file")
    if ((lines > 500)); then
        printf '%s: %d lines\n' "$file" "$lines"
        long=1
    fi
done <<<"$files"
((long == 0))

step "dependencies: libc, ash and our own crates only"
tree=$(cargo tree --workspace --all-features --target all -e normal,build,dev \
    --prefix none --no-dedupe --format '{p}')
foreign=0
while IFS= read -r line; do
    line=${line% (proc-macro)}
    case $line in
        "") ;;
        *" ($repo/"*")") ;;
        *" ("*) printf 'not allowed: %s\n' "$line"; foreign=1 ;;
        "libc v"* | "ash v"*) ;;
        *) printf 'not allowed: %s\n' "$line"; foreign=1 ;;
    esac
done <<<"$tree"
((foreign == 0))
sort -u <<<"$tree" | sed '/^$/d; s/ (.*//'

step "tests"
cargo test --workspace

step "all checks passed"
