#!/usr/bin/env bash
# The npm packages (M6.5), installed where a user would install them: the
# tarballs tools/pack.mjs made go into two new directories, one with
# `npm install`, one with `bun add`, and the binding's tests (the object
# layer, stale nodes, the examples and their golden image) run there
# against what was installed.
#
# The registry is an address nothing answers at: the packages install
# from their tarballs alone, and no package of the same name on npm can
# take their place. The window cases are not run here (no display); the
# low level's tests compare the source tree's constants, and stay in the
# rust-checks job.
#
#   check-node-packages.sh <directory with the tarballs> <new directory>
#
# Run from the repository's root, with node and bun on PATH.
set -euo pipefail

packages=$1
dest=$2
if [ -e "$dest" ]; then
  echo "$dest exists: the packages are installed into a new directory"
  exit 1
fi
main=$(ls "$packages"/erk-engine-[0-9]*.tgz)
platform=$(ls "$packages"/erk-engine-*-*.tgz | grep -v "^$main$")
if [ "$(echo "$main" | wc -l)" != 1 ] || [ "$(echo "$platform" | wc -l)" != 1 ]; then
  echo "expected erk-engine's tarball and one platform's in $packages"
  exit 1
fi
platform_name=$(basename "$platform" | sed 's/-[0-9][0-9.]*\.tgz$//')
echo "installing $(basename "$main") and $(basename "$platform")"

nowhere=http://127.0.0.1:9

# A new project: the tests, the examples and the golden image, and nothing
# of the package itself.
project() {
  mkdir -p "$1/test/golden" "$1/examples"
  printf '{ "private": true, "type": "module" }\n' > "$1/package.json"
  cp bindings/node/test/objects.test.ts bindings/node/test/stale.test.ts \
    bindings/node/test/examples.test.ts bindings/node/test/png.ts "$1/test/"
  cp bindings/node/examples/*.ts "$1/examples/"
  cp crates/erk/tests/golden/todomvc.png "$1/test/golden/"
}

# What was installed is the tarballs': the addon from the platform's
# package, no build of it in erk-engine.
installed() {
  test -f "$1/node_modules/$platform_name/erk.node" || { echo "no addon in $platform_name"; exit 1; }
  test ! -e "$1/node_modules/erk-engine/build" || { echo "erk-engine came with a build/"; exit 1; }
  test ! -e "$1/node_modules/erk-engine/src" || { echo "erk-engine came with its C source"; exit 1; }
}

project "$dest/npm"
(
  cd "$dest/npm"
  npm install --no-audit --no-fund --registry="$nowhere" --fetch-retries=0 "$main" "$platform"
  installed .
  node --test test/*.test.ts
)

project "$dest/bun"
(
  cd "$dest/bun"
  NPM_CONFIG_REGISTRY="$nowhere" bun add "$main" "$platform"
  installed .
  bun test ./test
)
echo "the packages install with npm and Bun, and their tests pass"
