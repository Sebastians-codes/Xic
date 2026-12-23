#!/usr/bin/env bash
# The checks every commit to xiq must pass. Stops at the first failure.
# (No format check yet: xiq has not been formatted with rustfmt.)
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

step() { printf '== %s\n' "$1"; }

# Old build directories first, as xic's checks do. Never fails the checks.
step "sweep build directories"
../xic/scripts/sweep-builds.sh || echo "the sweep failed"

step "clippy"
cargo clippy --all-targets -- -D warnings

step "tests"
cargo test

step "all checks passed"
