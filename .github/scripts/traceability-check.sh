#!/usr/bin/env bash
# Traceability gate (guardrail G10, task T0.11): the approved scenarios are the
# specification, so the tree must never drift from them.
#
# Usage: traceability-check.sh REQUIREMENTS_DIR FEATURES_DIR
#
# Fails when:
#   1. a requirement ID has no scenario,
#   2. a scenario carries no known requirement ID,
#   3. a scenario tag names no requirement,
#   4. a scenario is marked @wip, @ignore or @skip.
#
# Exit 0 when all four hold, 1 when one fails, 2 on a usage error.
set -euo pipefail

if [ $# -ne 2 ]; then
  echo "usage: $0 REQUIREMENTS_DIR FEATURES_DIR" >&2
  exit 2
fi
requirements="$1"
features="$2"
for dir in "$requirements" "$features"; do
  [ -d "$dir" ] || { echo "error: '$dir' is not a directory" >&2; exit 2; }
done

mapfile -t requirement_files < <(find "$requirements" -maxdepth 1 -type f -name '*.md' | LC_ALL=C sort)
mapfile -t feature_files < <(find "$features" -maxdepth 1 -type f -name '*.feature' | LC_ALL=C sort)
if [ "${#feature_files[@]}" -eq 0 ]; then
  echo "error: no *.feature files in '$features'" >&2
  exit 2
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

defined=""
if [ "${#requirement_files[@]}" -gt 0 ]; then
  defined="$(grep -hoE 'REQ-[A-Z]+-[0-9]+' "${requirement_files[@]}" || true)"
fi
tagged="$(grep -hoE '@REQ-[A-Z]+-[0-9]+' "${feature_files[@]}" | sed 's/^@//' || true)"
printf '%s\n' "$defined" | sed '/^$/d' | LC_ALL=C sort -u > "$tmp/defined"
printf '%s\n' "$tagged" | sed '/^$/d' | LC_ALL=C sort -u > "$tmp/tagged"

failed=0
report() {
  echo "::error::$1"
  failed=1
}

if [ ! -s "$tmp/defined" ]; then
  report "no requirement IDs found in '$requirements'"
fi

# 1. Every requirement has at least one scenario.
while IFS= read -r id; do
  report "requirement $id has no scenario"
done < <(LC_ALL=C comm -23 "$tmp/defined" "$tmp/tagged")

# 2. Every scenario carries at least one requirement ID.
untagged="$(awk '
  function count(s,   n) {
    n = 0
    while (match(s, /@REQ-[A-Z]+-[0-9]+/)) {
      n++
      s = substr(s, RSTART + RLENGTH)
    }
    return n
  }
  FNR == 1 { pending = 0 }
  /^[[:space:]]*@/ { pending += count($0); next }
  /^[[:space:]]*(Scenario|Scenario Outline):/ {
    if (pending == 0) printf "%s:%d: scenario has no @REQ-... tag\n", FILENAME, FNR
    pending = 0
    next
  }
  /^[[:space:]]*(Feature|Background|Rule):/ { pending = 0; next }
' "${feature_files[@]}")"
if [ -n "$untagged" ]; then
  while IFS= read -r line; do report "$line"; done <<< "$untagged"
fi

# 3. Every tagged ID names a requirement (catches a typo that rule 2 would hide).
while IFS= read -r id; do
  report "scenario tag $id names no requirement"
done < <(LC_ALL=C comm -13 "$tmp/defined" "$tmp/tagged")

# 4. No ignored or work-in-progress scenario.
while IFS= read -r hit; do
  report "scenario is marked work in progress: $hit"
done < <(grep -HnoE '@(wip|ignore|skip)\b' "${feature_files[@]}" || true)

if [ "$failed" -ne 0 ]; then
  exit 1
fi

scenarios="$(awk '/^[[:space:]]*(Scenario|Scenario Outline):/ { n++ } END { print n + 0 }' "${feature_files[@]}")"
echo "traceability gate: OK ($(LC_ALL=C wc -l < "$tmp/defined" | tr -d ' ') requirements, $scenarios scenarios)"
