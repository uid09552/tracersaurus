#!/usr/bin/env bash
# Approval-label gate for guarded paths (guardrails G1 and G2, task T0.8).
#
# Usage: approval-gate.sh LABELS < changed-files
#   LABELS         the pull request's labels, one per line (may be empty)
#   changed-files  the paths the pull request changes, one per line
#
# Exit 0 when every guarded path has its label, 1 otherwise. A person adds the
# label after approving the change; nothing in this script decides approval.
set -euo pipefail

labels="${1-}"
needs_api=0
needs_behavior=0

while IFS= read -r file || [ -n "$file" ]; do
  case "$file" in
    api/*) needs_api=1 ;;
    docs/requirements/* | tests/golden/*) needs_behavior=1 ;;
  esac
done

has_label() { grep -qx -- "$1" <<<"$labels"; }

failed=0
if [ "$needs_api" -eq 1 ] && ! has_label 'api-change-approved'; then
  echo "::error::PR edits api/** but has no 'api-change-approved' label (guardrail G1)."
  failed=1
fi
if [ "$needs_behavior" -eq 1 ] && ! has_label 'behavior-change-approved'; then
  echo "::error::PR edits docs/requirements/** or tests/golden/** but has no 'behavior-change-approved' label (guardrail G2)."
  failed=1
fi
if [ "$failed" -eq 1 ]; then exit 1; fi
echo "approval-labels gate: OK"
