#!/usr/bin/env bash
# Every function of erk.h is wrapped by each binding, or left out in its
# unwrapped.txt with a reason (M6 plan, decision 10; guard c). Both ways:
# a function the list leaves out but the binding calls, or a list entry
# erk.h no longer has, fails too, so the list cannot go stale.
#
# The Python binding calls the C functions as `lib.erk_name` in its
# package (bindings/python/erk), the only spelling it uses; the Go binding
# as `C.erk_name` in its package's own files (bindings/go/*.go, cgo's one
# spelling); the Node addon as `erk_name` in its C (bindings/node/src),
# with comments, strings and character literals taken out first. Their
# tests, examples and tools do not count.
set -euo pipefail

header=include/erk.h
if [ ! -f "$header" ]; then
  echo "no $header"
  exit 1
fi
# A declaration starts at the line's start: a return type, then the name.
declared=$(grep -oE '^[A-Za-z_][A-Za-z0-9_ ]*[ *]erk_[a-z0-9_]+\(' "$header" \
  | grep -oE 'erk_[a-z0-9_]+\($' | tr -d '(' | sort -u)
if [ "$(wc -l <<< "$declared")" -lt 50 ]; then
  echo "found too few functions in $header: the pattern no longer matches it"
  exit 1
fi

failed=0

check() {
  local binding=$1 used=$2 list=$3
  if [ ! -f "$list" ]; then
    echo "$binding: no $list"
    failed=1
    return
  fi
  local entries unreasoned left_out
  entries=$(grep -vE '^[[:space:]]*(#|$)' "$list" || [ $? -eq 1 ])
  unreasoned=$(grep -vE '^erk_[a-z0-9_]+[[:space:]]+[^[:space:]]' <<< "$entries" || [ $? -eq 1 ])
  if [ -n "$unreasoned" ]; then
    echo "$binding: $list entries need a function and a reason:"
    echo "$unreasoned"
    failed=1
  fi
  left_out=$(cut -d' ' -f1 <<< "$entries" | grep -E . | sort -u || [ $? -eq 1 ])

  local missing listed_used stale
  missing=$(comm -23 <(comm -23 <(echo "$declared") <(echo "$used")) <(echo "$left_out") | grep -E . || [ $? -eq 1 ])
  listed_used=$(comm -12 <(echo "$left_out") <(echo "$used") | grep -E . || [ $? -eq 1 ])
  stale=$(comm -23 <(echo "$left_out") <(echo "$declared") | grep -E . || [ $? -eq 1 ])
  unknown=$(comm -23 <(echo "$used") <(echo "$declared") | grep -E . || [ $? -eq 1 ])
  if [ -n "$missing" ]; then
    echo "$binding: erk.h functions neither wrapped nor in $list:"
    echo "$missing"
    failed=1
  fi
  if [ -n "$listed_used" ]; then
    echo "$binding: $list leaves out functions the binding calls:"
    echo "$listed_used"
    failed=1
  fi
  if [ -n "$stale" ]; then
    echo "$binding: $list names functions erk.h does not have:"
    echo "$stale"
    failed=1
  fi
  if [ -n "$unknown" ]; then
    echo "$binding: calls functions erk.h does not have:"
    echo "$unknown"
    failed=1
  fi
}

package=bindings/python/erk
if [ ! -d "$package" ]; then
  echo "no $package"
  exit 1
fi
python_used=$(grep -rhoE '\blib\.erk_[a-z0-9_]+' --include='*.py' "$package" \
  | sed 's/^lib\.//' | sort -u || [ $? -eq 1 ])
check python "$python_used" bindings/python/unwrapped.txt

module=bindings/go
if ! ls "$module"/*.go > /dev/null 2>&1; then
  echo "no Go package in $module"
  exit 1
fi
go_used=$(find "$module" -maxdepth 1 -name '*.go' ! -name '*_test.go' -print0 \
  | xargs -0 grep -hoE '\bC\.erk_[a-z0-9_]+' | sed 's/^C\.//' | sort -u || [ $? -eq 1 ])
check go "$go_used" bindings/go/unwrapped.txt

addon=bindings/node/src
if ! ls "$addon"/*.c > /dev/null 2>&1; then
  echo "no addon C in $addon"
  exit 1
fi
# One pass from the left: a comment's or a string's start is taken before
# what is inside it, so "/*" in a string and a quote in a comment are text.
uncommented=$(perl -0777 -pe '
  s{/\*.*?\*/|//[^\n]*|"(?:\\.|[^"\\\n])*"|'"'"'(?:\\.|[^'"'"'\\\n])*'"'"'}{ }gs
' "$addon"/*.c)
node_used=$(grep -oE '\berk_[a-z0-9_]+' <<< "$uncommented" | sort -u || [ $? -eq 1 ])
check node "$node_used" bindings/node/unwrapped.txt

exit "$failed"
