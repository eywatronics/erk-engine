#!/usr/bin/env bash
# Stage the Node binding where the repository is out of reach (M6.4, guard
# b), laid out as the Go binding's is:
#
#   <dest>/erk   what the release archive holds: erk.h, the shared library
#                (and on Windows its import library, which clang links
#                against), the licences;
#   <dest>/node  the package, bindings/node, without what its own tools
#                fetch or build (node_modules, build/), and Rust's TodoMVC
#                golden image in test/golden/, the oracle the TypeScript
#                TodoMVC's frame must equal (M6 plan, decision 11).
#
# There `npm ci` fetches the build's headers, build.mjs compiles the addon
# against <dest>/erk and the tests run; an addon that reached into
# include/, crates/ or target/ would fail there instead of working by
# accident.
#
#   stage-node-binding.sh <library> <new directory>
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

mkdir -p "$dest/erk" "$dest/node"
cp include/erk.h LICENSE-MIT LICENSE-APACHE "$dest/erk/"
cp "$library" "$dest/erk/"
case "$library" in
  *.dll)
    if [ ! -f "$library.lib" ]; then
      echo "no import library at $library.lib"
      exit 1
    fi
    cp "$library.lib" "$dest/erk/"
    ;;
esac

tar -C bindings/node --exclude=./node_modules --exclude=./build -cf - . \
  | tar -C "$dest/node" -xf -
mkdir -p "$dest/node/test/golden"
cp crates/erk/tests/golden/todomvc.png "$dest/node/test/golden/"
for left in node_modules build; do
  if [ -e "$dest/node/$left" ]; then
    echo "staged $left with the package: it is the package's tools' to make"
    exit 1
  fi
done
echo "staged in $dest"
