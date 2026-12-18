#!/usr/bin/env bash
# Tests for no-dev-mode-in-deploy.sh (REQ-DEV-009). Run by `make verify-ci`.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
check="$here/no-dev-mode-in-deploy.sh"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
fails=0

# case NAME WANT FILE CONTENT
case_() {
  local name="$1" want="$2" file="$3" content="$4" d="$tmp/$1"
  mkdir -p "$d/$(dirname "$file")"
  printf '%s\n' "$content" >"$d/$file"
  "$check" "$d" >"$tmp/out" 2>&1; local got=$?
  if [ "$got" -eq "$want" ]; then echo "ok   $name"; else echo "FAIL $name (exit $got, want $want)"; sed 's/^/     /' "$tmp/out"; fails=$((fails+1)); fi
}

case_ clean-dockerfile      0 backend/Dockerfile 'CMD ["/app/tracersaurus","serve"]'
case_ dockerfile-flag       1 backend/Dockerfile 'CMD ["/app/tracersaurus","serve","--dev-mode"]'
case_ helm-template-flag    1 charts/tracersaurus/templates/deployment.yaml '  args: ["serve", "--dev-mode"]'
case_ helm-values-env       1 deploy/values.yaml 'DEV_MODE: "true"'
case_ compose-flag          1 docker-compose.yml '    command: serve --dev-mode'
case_ workflow-flag         1 .github/workflows/deploy.yml '      - run: tracersaurus serve --dev-mode'
case_ local-dev-compose-ok  0 deploy/compose/compose.dev.yaml '    command: ["serve", "--dev-mode"]'
case_ other-compose-in-dir  1 deploy/compose/compose.yaml '    command: ["serve", "--dev-mode"]'
case_ docs-may-mention-it   0 docs/guides/dev-mode.md 'run with --dev-mode locally'
case_ makefile-may-test-it  0 Makefile 'docker-test: ## no --dev-mode'

exit "$fails"
