#!/usr/bin/env bash
# The host languages' measurements (M6.6) from bindings staged as CI stages
# them, over one library: memory.ps1 and b21.ps1 run what this lays out.
#
#   <dest>/python   stage-python-binding.sh's layout ($PYTHON needs cffi)
#   <dest>/go       stage-go-binding.sh's; bin/ holds the built programs
#   <dest>/node     stage-node-binding.sh's, with node_modules and the addon
#   <dest>/c        counter.c and b21.c built, the library beside them
#
# Windows, Git Bash, by hand, like tests/memory-compare: it needs Go, Node,
# a C compiler for cgo and the addon ($CC, gcc by default; MinGW-w64), and
# $PYTHON with cffi.
#
#   tests/hosts/stage.sh <library> <new directory>
#   tests/hosts/stage.sh target/release/erk_ffi.dll "$TEMP/erk-hosts"
set -euo pipefail
library=$1
dest=$2
cc=${CC:-gcc}
if [ ! -f "$library" ]; then
  echo "no library at $library: cargo build --release -p erk-ffi"
  exit 1
fi
if [ -e "$dest" ]; then
  echo "$dest exists: give a new directory"
  exit 1
fi
cd "$(dirname "$0")/../.."
mkdir -p "$dest"
dest=$(cd "$dest" && pwd -W 2>/dev/null || pwd)

bash .github/scripts/stage-python-binding.sh "$library" "$dest/python"

bash .github/scripts/stage-go-binding.sh "$library" "$dest/go"
(
  cd "$dest/go/go"
  export CGO_ENABLED=1 CC="$cc" CGO_CFLAGS="-I$dest/go/erk" CGO_LDFLAGS="-L$dest/go/erk"
  mkdir -p ../bin
  go build -o ../bin/hello.exe ./examples/hello
  for program in b21 window bare; do
    go build -o "../bin/$program.exe" "./bench/$program"
  done
  cp ../erk/"$(basename "$library")" ../bin/
)

bash .github/scripts/stage-node-binding.sh "$library" "$dest/node"
(
  cd "$dest/node/node"
  npm ci --ignore-scripts --no-audit --no-fund
  CC="$cc" node build.mjs ../erk
)

mkdir -p "$dest/c"
for program in counter b21; do
  "$cc" -std=c11 -O2 -Wall -Wextra -Werror -Iinclude "examples/c/$program.c" "$library" \
    -o "$dest/c/$program.exe"
done
cp "$library" "$dest/c/"
echo "staged in $dest"
