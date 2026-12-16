#!/usr/bin/env bash
# A release build stays within its size budget in .github/size-budget.txt,
# and a budget only goes up with a written reason. Each budget was set from
# a measurement, not a guess: the `erk` binary's in M1.0, the libraries the
# Python wheels ship in M6.2.
#
# The file holds one line per budget, named by the file it limits:
#   <name> <bytes>  [# raised: <reason>]
#
# usage: check-size-budget.sh <name> <file> [base commit]
set -euo pipefail

name=${1:?usage: check-size-budget.sh <name> <file> [base commit]}
measured=${2:?usage: check-size-budget.sh <name> <file> [base commit]}
base=${3:-}
budgets=.github/size-budget.txt
[ -f "$measured" ] || { echo "$measured is missing"; exit 1; }
[ -f "$budgets" ] || { echo "$budgets is missing"; exit 1; }

# The budget's lines: those that are not comments and start with the name.
# The header's example line is a comment, so its "# raised:" is never read
# as a reason.
budget_lines() { grep -vE '^[[:space:]]*(#|$)' | awk -v name="$name" '$1 == name' || true; }
# The budget in bytes: the second field, before any comment.
budget_of() { budget_lines | head -1 | sed 's/#.*//' | awk '{ print $2 }'; }
# The reason written on that line after "# raised:", or nothing.
reason_of() { budget_lines | head -1 | sed -n 's/.*# raised:[[:space:]]*//p'; }

count=$(budget_lines < "$budgets" | wc -l | tr -d ' ')
if [ "$count" -gt 1 ]; then
  echo "$budgets has $count budgets for $name; only one is read"
  exit 1
fi
budget=$(budget_of < "$budgets")
size=$(wc -c < "$measured" | tr -d ' ')
if ! [[ "$budget" =~ ^[0-9]+$ ]]; then
  echo "$budgets holds no budget for $name ($size bytes measured)"
  exit 1
fi
echo "$name: $size bytes, budget $budget bytes ($((size * 100 / budget))% of it)"

fail=0
if [ "$size" -gt "$budget" ]; then
  echo "$name is over its size budget"
  fail=1
fi

# Raising a budget needs a reason, written on its line. A base that is not
# in the checkout fails: read as "no budget then", it would let any raise by.
if [ -n "$base" ] && ! git cat-file -e "$base^{commit}" 2>/dev/null; then
  echo "the base commit $base is not in this checkout"
  exit 1
fi
if [ -n "$base" ] && git cat-file -e "$base:$budgets" 2>/dev/null; then
  old=$(git show "$base:$budgets" | budget_of)
  if [[ "$old" =~ ^[0-9]+$ ]] && [ "$budget" -gt "$old" ]; then
    reason=$(reason_of < "$budgets")
    was=$(git show "$base:$budgets" | reason_of)
    if [ -z "$reason" ] || [ "$reason" = "$was" ]; then
      echo "$name's budget raised from $old to $budget without a new '# raised: reason'"
      fail=1
    else
      echo "$name's budget raised from $old to $budget: $reason"
    fi
  fi
fi
exit $fail
