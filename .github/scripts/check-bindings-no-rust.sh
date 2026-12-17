#!/usr/bin/env bash
# The bindings are built from erk.h and the library alone (M6 plan,
# decisions 2 and 12; guard b): nothing under bindings/ is Rust or builds
# Rust, and the one header of the project they include is erk.h. CI also
# tests each binding staged where the repository is out of reach
# (stage-python-binding.sh).
#
# Rust: a crate manifest (any case: Windows and macOS file systems ignore
# it), a Rust source, a build backend that compiles Rust (maturin,
# setuptools-rust) or a Rust binding generator (PyO3). Headers: an
# #include or #import in C, C++, Objective-C or a Go cgo preamble (whose
# lines are comments: `// #include "erk.h"`) names erk.h, or a system
# header in <> that is neither a path out (`..`) nor one of Erk's.
#
# The files are git's: tracked, or new and not ignored. What a binding's
# own tools fetch or build (node_modules, build/) is ignored and not the
# binding's code; a file added to it anyway is tracked, and checked.
set -euo pipefail

if [ ! -d bindings ]; then
  echo "no bindings/ directory: this check looks at nothing"
  exit 1
fi

listing=$(mktemp)
trap 'rm -f "$listing"' EXIT
git ls-files -z --cached --others --exclude-standard -- bindings > "$listing"
files=()
while IFS= read -r -d '' file; do
  # A tracked file deleted in the working tree is not there to read.
  if [ -f "$file" ]; then
    files+=("$file")
  fi
done < "$listing"
if [ "${#files[@]}" -lt 10 ]; then
  echo "git lists ${#files[@]} files under bindings/: this check looks at nothing"
  exit 1
fi

failed=0

rust=$(printf '%s\n' "${files[@]}" | grep -iE '(^|/)(cargo\.toml|cargo\.lock|[^/]*\.rs)$' \
  || [ $? -eq 1 ])
if [ -n "$rust" ]; then
  echo "Rust under bindings/; a binding is built from erk.h and the library:"
  echo "$rust"
  failed=1
fi

builders=$(grep -HniE 'maturin|setuptools[-_]rust|pyo3|cargo (build|rustc)' -- "${files[@]}" \
  || [ $? -eq 1 ])
if [ -n "$builders" ]; then
  echo "something under bindings/ builds Rust:"
  echo "$builders"
  failed=1
fi

directive='[[:space:]]*(//|/?\*)?[[:space:]]*#[[:space:]]*(include|import)[[:space:]]*'
# grep -Hn prints path:line:text, so the directive follows that prefix.
includes=$(grep -HnE "^$directive"'["<]' -- "${files[@]}" | sed -E 's/^([^:]*):([0-9]+):/\1@\2@/' \
  || [ $? -eq 1 ])
at="^[^@]*@[0-9]+@$directive"
others=$(grep -vE "$at"'("erk\.h"|<erk\.h>|<[^">]+>)' <<< "$includes" || [ $? -eq 1 ])
escapes=$(grep -E "$at"'<([^>]*\.\.|[^>]*erk[^>]*)>' <<< "$includes" \
  | grep -vE '<erk\.h>' || [ $? -eq 1 ])
if [ -n "$others$escapes" ]; then
  echo "a binding includes a project header other than erk.h:"
  printf '%s\n' "$others" "$escapes" | grep -E . || true
  failed=1
fi

exit "$failed"
