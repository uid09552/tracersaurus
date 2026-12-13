#!/usr/bin/env bash
# Tests for openapi-breaking.sh and openapi-lint.sh (task T1.7): the checks
# pass on the approved spec and fail on a deliberate change.
set -uo pipefail
cd "$(dirname "$0")/../.."
spec=api/openapi.yaml
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
fail=0
check() { # name expected-exit actual-exit
  if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1 (expected exit $2, got $3)"; fail=1; fi
}
breaking() { .github/scripts/openapi-breaking.sh "$1" "$2" "${3-}" >"$tmp/out" 2>&1; }
lint() { .github/scripts/openapi-lint.sh "$1" >"$tmp/out" 2>&1; }

# --- breaking-change check ---
breaking "$spec" "$spec"; check "same spec: no breaking change" 0 $?

# Breaking: remove the /me operation.
python3 -I - "$spec" "$tmp/removed.yaml" <<'PY'
import sys,re
t=open(sys.argv[1]).read()
t=t.replace("operationId: getMe","operationId: getMeRenamed",1)
t=re.sub(r"\n  /me:\n    get:", "\n  /me-moved:\n    get:", t, count=1)
open(sys.argv[2],"w").write(t)
PY
breaking "$spec" "$tmp/removed.yaml"; check "removed path fails" 1 $?
breaking "$spec" "$tmp/removed.yaml" "api-breaking-approved"; check "removed path with approval label passes" 0 $?
breaking "$spec" "$tmp/removed.yaml" "other-label"; check "unrelated label does not approve" 1 $?

python3 -I - "$spec" "$tmp/compatible.yaml" <<'PY'
import sys
t=open(sys.argv[1]).read()
new_path = """  /ping:
    get:
      tags: [projects]
      operationId: ping
      summary: A new read-only operation
      x-roles: [viewer, user]
      responses:
        '204':
          description: No content
        '401': { $ref: '#/components/responses/Unauthorized' }

"""
t=t.replace("  /projects:\n", new_path+"  /projects:\n",1)
open(sys.argv[2],"w").write(t)
PY
cmp -s "$spec" "$tmp/compatible.yaml" && { echo "FAIL compatible fixture did not change"; fail=1; }
breaking "$spec" "$tmp/compatible.yaml"; check "a new operation is compatible" 0 $?

# --- Spectral ---
lint "$spec"; check "Spectral passes on the approved spec" 0 $?
sed '0,/x-roles: \[viewer, user\]/{//d}' "$spec" >"$tmp/noroles.yaml"
lint "$tmp/noroles.yaml"; check "missing x-roles fails" 1 $?
sed '0,/displayName: { type: string }/s//display_name: { type: string }/' "$spec" >"$tmp/snake.yaml"
lint "$tmp/snake.yaml"; check "snake_case property fails" 1 $?
python3 -I - "$spec" "$tmp/nolimit.yaml" <<'PY'
import sys
t=open(sys.argv[1]).read()
i=t.index("operationId: listProjects")
j=t.index("- $ref: '#/components/parameters/Limit'", i)
t=t[:j]+"- $ref: '#/components/parameters/Cursor'"+t[j+len("- $ref: '#/components/parameters/Limit'"):]
open(sys.argv[2],"w").write(t)
PY
lint "$tmp/nolimit.yaml"; check "collection without limit fails" 1 $?
python3 -I - "$spec" "$tmp/noproblem.yaml" <<'PY'
import sys,re
t=open(sys.argv[1]).read()
i=t.index("operationId: getMe")
j=t.index("\n  /projects:", i)
seg=re.sub(r"        '4\d\d': .*\n","",t[i:j])
open(sys.argv[2],"w").write(t[:i]+seg+t[j:])
PY
lint "$tmp/noproblem.yaml"; check "operation without a problem response fails" 1 $?

exit $fail
