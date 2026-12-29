#!/usr/bin/env bash
# The C ABI is a host of erk like the shell (p1-contract §1.1, M7.6): its
# project dependencies are erk and erk-devtools, itself a host of erk
# alone (check-devtools-deps.sh). A dependency on erk-renderer, erk-dom or
# erk-style would give every language binding a way into the engine past
# erk's API and its guards. Normal and build dependencies, every target
# and every feature; a renamed dependency shows under its package's name,
# and a path dependency counts whatever its name (cargo tree shows its
# local path). A failing cargo tree fails the step.
set -euo pipefail

tree=$(cargo tree -p erk-ffi -e normal,build --target all --all-features --locked \
  --depth 1 --prefix none)
deps=$(tail -n +2 <<< "$tree" | { grep -E '^erk| \((/|[A-Za-z]:)' || true; } | cut -d' ' -f1 | sort -u)
if [ "$deps" != $'erk\nerk-devtools' ]; then
  echo "erk-ffi's project dependencies must be erk and erk-devtools, not:"
  echo "$deps"
  exit 1
fi
