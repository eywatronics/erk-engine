#!/usr/bin/env bash
# Stage the Python binding where the repository is out of reach (M6.1,
# guard b): a new directory holding bindings/python, erk.h and the library
# CI built, nothing else. The binding's declarations are generated there
# from that erk.h, and its tests run there; a binding that reached into
# crates/ or target/ would fail here instead of working by accident.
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
cp "$library" "$dest/erk/"
(cd "$dest" && "${PYTHON:-python}" build_ffi.py)
echo "staged in $dest"
