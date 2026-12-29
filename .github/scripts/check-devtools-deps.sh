#!/usr/bin/env bash
# erk-devtools is an Erk host like any other (M7 plan, decision 1): its one
# project dependency is erk, and it reaches the engine only through erk's
# public API. A dependency on erk-renderer, erk-dom or erk-style would let
# DevTools read what no host can, and what it shows would stop being proof
# that a host can show it. Normal and build dependencies, every target and
# every feature; a renamed dependency shows under its package's name, and
# a path dependency counts whatever its name (cargo tree shows its local
# path), so a crate outside the workspace's `erk` names is caught too. A
# failing cargo tree fails the step.
set -euo pipefail

tree=$(cargo tree -p erk-devtools -e normal,build --target all --all-features --locked \
  --depth 1 --prefix none)
deps=$(tail -n +2 <<< "$tree" | { grep -E '^erk| \((/|[A-Za-z]:)' || true; } | cut -d' ' -f1 | sort -u)
if [ "$deps" != "erk" ]; then
  echo "erk-devtools' project dependencies must be erk alone, not:"
  echo "$deps"
  exit 1
fi
