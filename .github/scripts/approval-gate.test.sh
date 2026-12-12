#!/usr/bin/env bash
# Tests for approval-gate.sh. Run by `make verify-ci`.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
gate="$here/approval-gate.sh"
fails=0

# check NAME EXPECTED_EXIT LABELS FILES...
check() {
  local name="$1" want="$2" labels="$3"; shift 3
  local got
  printf '%s\n' "$@" | "$gate" "$labels" >/dev/null 2>&1
  got=$?
  if [ "$got" -eq "$want" ]; then echo "ok   $name"; else echo "FAIL $name (exit $got, want $want)"; fails=$((fails + 1)); fi
}

check "no guarded paths, no labels"             0 ""                          backend/src/main.rs README.md
check "api change without label fails"          1 ""                          api/openapi.yaml
check "api change with label passes"            0 "api-change-approved"       api/openapi.yaml
check "api change with wrong label fails"       1 "behavior-change-approved"  api/openapi.yaml
check "requirements without label fails"        1 ""                          docs/requirements/features/projects.feature
check "golden without label fails"              1 "api-change-approved"       tests/golden/README.md
check "golden with label passes"                0 "behavior-change-approved"  tests/golden/README.md
check "both kinds need both labels"             1 "api-change-approved"       api/openapi.yaml tests/golden/x.json
check "both kinds with both labels pass"        0 $'ci\napi-change-approved\nbehavior-change-approved' api/openapi.yaml docs/requirements/a.md
check "label must match exactly"                1 "api-change-approved-later" api/openapi.yaml
check "path prefix must match exactly"          0 ""                          backend/api/x.rs docs/requirements.md
check "several paths in one argument"           1 ""                          "$(printf 'README.md\napi/openapi.yaml')"

if [ "$fails" -ne 0 ]; then echo "$fails approval-gate test(s) failed"; exit 1; fi
echo "approval-gate tests: all passed"
