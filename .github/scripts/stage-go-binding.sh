#!/usr/bin/env bash
# Stage the Go binding where the repository is out of reach (M6.3, guard
# b), laid out as a user gets it (M6 plan, open question: the library's
# distribution):
#
#   <dest>/erk  what the release archive holds: erk.h, the shared library,
#               erk.pc for pkg-config, the licences;
#   <dest>/go   the module, bindings/go, as `go get` fetches it.
#
# The tests run in <dest>/go with CGO_CFLAGS and CGO_LDFLAGS from erk.pc;
# a binding that reached into crates/ or target/ would fail there instead
# of working by accident. The tests get one thing more: Rust's TodoMVC
# golden image, the oracle the Go TodoMVC's frame must equal (M6 plan,
# decision 11).
#
#   stage-go-binding.sh <library> <new directory>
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

mkdir -p "$dest/erk" "$dest/go"
cp include/erk.h LICENSE-MIT LICENSE-APACHE "$dest/erk/"
cp "$library" "$dest/erk/"
# Linked by its name: liberk_ffi.so, liberk_ffi.dylib, or erk_ffi.dll,
# which MinGW's ld links directly.
libs='-L${libdir} -lerk_ffi'
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) prefix=$(cd "$dest/erk" && pwd -W) ;;
  *)
    prefix=$(cd "$dest/erk" && pwd)
    # Found where it lies when the program runs, without LD_LIBRARY_PATH.
    libs="$libs"' -Wl,-rpath,${libdir}'
    ;;
esac
cat > "$dest/erk/erk.pc" <<EOF
prefix=$prefix
libdir=\${prefix}
includedir=\${prefix}

Name: erk
Description: Erk, an embedded HTML/CSS UI engine: its C ABI
Version: 0.$(sed -nE 's/^#define ERK_ABI_VERSION ([0-9]+)$/\1/p' include/erk.h).0
Cflags: -I\${includedir}
Libs: $libs
EOF

cp -R bindings/go/. "$dest/go/"
mkdir -p "$dest/go/examples/todomvc/testdata"
cp crates/erk/tests/golden/todomvc.png "$dest/go/examples/todomvc/testdata/"
echo "staged in $dest"
