#!/usr/bin/env bash
# Stage the Python binding where the repository is out of reach (M6.1,
# guard b): a new directory holding bindings/python, erk.h, the library
# CI built and the licences the wheel carries, nothing else. The
# binding's declarations are generated there from that erk.h, and its
# tests run there; a binding that reached into crates/ or target/ would
# fail here instead of working by accident. The tests get one thing more:
# Rust's TodoMVC golden image, the oracle the Python TodoMVC's frame must
# equal (M6 plan, decision 11).
#
#   stage-python-binding.sh <library> <new directory>
set -euo pipefail

library=$1
dest=$2
if [ ! -f "$library" ]; then
  echo "no library at $library: build erk-ffi first"
  exit 1
fi
if [ -e "$dest" ]; then
  echo "$dest exists: the binding is staged into a new directory"
  exit 1
fi

mkdir -p "$dest"
cp -R bindings/python/. "$dest/"
cp include/erk.h "$dest/erk/erk.h"
cp LICENSE-MIT LICENSE-APACHE "$dest/"
cp "$library" "$dest/erk/"
mkdir -p "$dest/tests/golden"
cp crates/erk/tests/golden/todomvc.png "$dest/tests/golden/"
(cd "$dest" && "${PYTHON:-python}" build_ffi.py)
echo "staged in $dest"
