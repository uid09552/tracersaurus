#!/usr/bin/env bash
# Tests for traceability-check.sh. Run by `make verify-ci`.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
check="$here/traceability-check.sh"
fails=0

root="$(mktemp -d)"
trap 'rm -rf "$root"' EXIT

# new_tree NAME: an empty requirements and features directory for one case.
new_tree() {
  mkdir -p "$root/$1/reqs" "$root/$1/features"
  printf '%s\n' "$root/$1"
}

# reqs TREE ID...: the requirements, one row per ID.
reqs() {
  local dir="$1" id
  shift
  for id in "$@"; do printf '| %s | requirement text |\n' "$id" >> "$dir/reqs/area.md"; done
}

# gherkin TREE CONTENT: the only feature file of the case.
gherkin() {
  printf '%s\n' "$2" > "$1/features/one.feature"
}

# expect NAME WANT_EXIT TREE
expect() {
  local name="$1" want="$2" tree="$3" got
  "$check" "$tree/reqs" "$tree/features" >/dev/null 2>&1
  got=$?
  if [ "$got" -eq "$want" ]; then
    echo "ok   $name"
  else
    echo "FAIL $name (exit $got, want $want)"
    fails=$((fails + 1))
  fi
}

t=$(new_tree clean)
reqs "$t" REQ-A-001
gherkin "$t" 'Feature: fixture

  @REQ-A-001
  Scenario: one
    Given a step'
expect "clean tree passes" 0 "$t"

t=$(new_tree missing-scenario)
reqs "$t" REQ-A-001 REQ-A-002
gherkin "$t" 'Feature: fixture

  @REQ-A-001
  Scenario: one
    Given a step'
expect "requirement without a scenario fails" 1 "$t"

t=$(new_tree untagged-scenario)
reqs "$t" REQ-A-001
gherkin "$t" 'Feature: fixture

  Scenario: one
    Given a step'
expect "scenario without a tag fails" 1 "$t"

t=$(new_tree second-scenario-untagged)
reqs "$t" REQ-A-001
gherkin "$t" 'Feature: fixture

  @REQ-A-001
  Scenario: one
    Given a step

  Scenario: two
    Given a step'
expect "one untagged scenario among tagged ones fails" 1 "$t"

t=$(new_tree unknown-tag)
reqs "$t" REQ-A-001
gherkin "$t" 'Feature: fixture

  @REQ-A-001 @REQ-A-999
  Scenario: one
    Given a step'
expect "a tag that names no requirement fails" 1 "$t"

t=$(new_tree wip)
reqs "$t" REQ-A-001
gherkin "$t" 'Feature: fixture

  @REQ-A-001 @wip
  Scenario: one
    Given a step'
expect "@wip fails" 1 "$t"

t=$(new_tree ignore)
reqs "$t" REQ-A-001
gherkin "$t" 'Feature: fixture

  @REQ-A-001 @ignore
  Scenario: one
    Given a step'
expect "@ignore fails" 1 "$t"

t=$(new_tree blank-line)
reqs "$t" REQ-A-001
gherkin "$t" 'Feature: fixture

  @REQ-A-001

  Scenario: one
    Given a step'
expect "a blank line between tag and scenario keeps the tag" 0 "$t"

t=$(new_tree two-tags)
reqs "$t" REQ-A-001 REQ-A-002
gherkin "$t" 'Feature: fixture

  @REQ-A-001 @REQ-A-002
  Scenario: one
    Given a step'
expect "two requirement tags on one scenario pass" 0 "$t"

t=$(new_tree outline)
reqs "$t" REQ-A-001
gherkin "$t" 'Feature: fixture

  @REQ-A-001
  Scenario Outline: one
    Given a step with <value>

    Examples:
      | value |
      | a     |'
expect "a scenario outline counts as a scenario" 0 "$t"

t=$(new_tree empty-requirements)
gherkin "$t" 'Feature: fixture

  @REQ-A-001
  Scenario: one
    Given a step'
expect "a tree without requirements fails" 1 "$t"

"$check" >/dev/null 2>&1
got=$?
if [ "$got" -eq 2 ]; then
  echo "ok   usage error is exit 2"
else
  echo "FAIL usage error is exit 2 (exit $got, want 2)"
  fails=$((fails + 1))
fi

if [ "$fails" -ne 0 ]; then
  echo "$fails traceability-check test(s) failed"
  exit 1
fi
echo "traceability-check tests: all passed"
