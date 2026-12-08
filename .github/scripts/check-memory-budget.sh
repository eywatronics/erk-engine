#!/usr/bin/env bash
# B16's heap stays within the memory budget in .github/memory-budget.txt,
# and a budget only goes up with a written reason. The budgets were set
# from a measured baseline (M5.13), not a guess.
#
# The measurement is the output of `erk`'s memory example, whose lines
# `B16 <key> <bytes>` give each page's live heap once idle and its peak.
# Every key the example measures has a budget and every budget is
# measured: a page added without a budget, or a budget left for a page
# no longer measured, fails.
#
# usage: check-memory-budget.sh <measurement> [base commit]
set -euo pipefail

measured=${1:?usage: check-memory-budget.sh <measurement> [base commit]}
base=${2:-}
file=.github/memory-budget.txt
[ -f "$measured" ] || { echo "$measured is missing"; exit 1; }
[ -f "$file" ] || { echo "$file is missing"; exit 1; }

# A budget file's entries: "<key> <bytes>", comments and blank lines
# aside. The header's example line is a comment, so its "# raised:" is
# never read as a reason.
entries() { grep -vE '^[[:space:]]*(#|$)' || true; }
# The bytes on a key's line, or nothing.
budget_of() { entries | awk -v key="$1" '$1 == key && !seen++ { print $2 }'; }
# The reason written on a key's line after "# raised:", or nothing.
reason_of() {
  entries | awk -v key="$1" '$1 == key && !seen++ { print }' |
    sed -n 's/.*# raised:[[:space:]]*//p'
}
# The bytes the example measured for a key, or nothing.
measured_of() { awk -v key="$1" '$1 == "B16" && $2 == key && !seen++ { print $3 }' <<< "$measurement"; }

# The measurement without carriage returns: Windows writes them.
measurement=$(tr -d '' < "$measured")
keys=$(entries < "$file" | awk '{ print $1 }')
[ -n "$keys" ] || { echo "$file holds no budget"; exit 1; }
measured_keys=$(awk '$1 == "B16" { print $2 }' <<< "$measurement")
[ -n "$measured_keys" ] || { echo "$measured holds no B16 measurement"; exit 1; }

# The base's budget file, read once: nothing, if it had none.
base_budgets=
if [ -n "$base" ] && git cat-file -e "$base:$file" 2>/dev/null; then
  base_budgets=$(git show "$base:$file")
fi

fail=0
duplicates=$(printf '%s\n' "$keys" | sort | uniq -d)
if [ -n "$duplicates" ]; then
  echo "budgets given twice (only the first would be read): $(echo $duplicates)"
  fail=1
fi
twice=$(printf '%s\n' "$measured_keys" | sort | uniq -d)
if [ -n "$twice" ]; then
  echo "measured twice: $(echo $twice)"
  fail=1
fi

for key in $measured_keys; do
  if [ -z "$(budget_of "$key" < "$file")" ]; then
    echo "$key is measured but has no budget in $file"
    fail=1
  fi
done

for key in $keys; do
  budget=$(budget_of "$key" < "$file")
  if ! [[ "$budget" =~ ^[1-9][0-9]*$ ]]; then
    echo "$key's budget is not a number of bytes: '$budget'"
    fail=1
    continue
  fi
  bytes=$(measured_of "$key")
  if ! [[ "$bytes" =~ ^[0-9]+$ ]]; then
    echo "$key has a budget but no measurement in $measured"
    fail=1
    continue
  fi
  echo "$key: $bytes bytes, budget $budget bytes ($((bytes * 100 / budget))% of it)"
  if [ "$bytes" -gt "$budget" ]; then
    echo "$key is over its memory budget"
    fail=1
  fi

  # Raising a budget needs a reason, written on its line.
  if [ -n "$base_budgets" ]; then
    old=$(budget_of "$key" <<< "$base_budgets")
    if [[ "$old" =~ ^[0-9]+$ ]] && [ "$budget" -gt "$old" ]; then
      reason=$(reason_of "$key" < "$file")
      was=$(reason_of "$key" <<< "$base_budgets")
      if [ -z "$reason" ] || [ "$reason" = "$was" ]; then
        echo "$key's budget raised from $old to $budget without a new '# raised: reason'"
        fail=1
      else
        echo "$key's budget raised from $old to $budget: $reason"
      fi
    fi
  fi
done
exit $fail
