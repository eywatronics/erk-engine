#!/usr/bin/env bash
# Every language binding goes through the C ABI (p1-embedded §3.3, M6
# guard a): in the workspace only erk-ffi, the C ABI, erk-shell, the
# Rust shell, and erk-devtools, a Rust host that the shell opens (M7 plan,
# decision 1), depend on erk. A binding crate that linked erk directly
# would be a second, unguarded way in. Normal and build dependencies,
# every target and feature; a renamed dependency shows under its
# package's name. Dev dependencies are tests', not what ships. The fuzz
# crate depends on erk on purpose (the mutations interpreter) and is not
# in the workspace.
#
# `cargo tree -p erk --invert` would list nothing at all: the package to
# invert is the argument of --invert. The first line must be erk itself,
# or the check is looking at the wrong tree. A failing cargo tree fails
# the step.
set -euo pipefail

tree=$(cargo tree --workspace --invert erk -e normal,build --target all --all-features --locked \
  --depth 1 --prefix none)
root=$(head -n 1 <<< "$tree" | cut -d' ' -f1)
if [ "$root" != "erk" ]; then
  echo "cargo tree did not start at erk but at: $root"
  exit 1
fi
dependents=$(tail -n +2 <<< "$tree" | cut -d' ' -f1 | sort -u)
expected=$'erk-devtools\nerk-ffi\nerk-shell'
if [ "$dependents" != "$expected" ]; then
  echo "only erk-devtools, erk-ffi and erk-shell may depend on erk; the bindings go through the C ABI. Found:"
  echo "$dependents"
  exit 1
fi
