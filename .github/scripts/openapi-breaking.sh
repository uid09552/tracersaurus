#!/usr/bin/env bash
# Breaking-change check of the API contract (task T1.7, api-guidelines "Compatibility").
# Usage: openapi-breaking.sh BASE_SPEC NEW_SPEC [LABELS]
#   BASE_SPEC  the spec on the base branch
#   NEW_SPEC   the spec in this change
#   LABELS     the pull request's labels, one per line (may be empty)
# Exit 0 when nothing breaks, or when a person approved it with the
# `api-breaking-approved` label; exit 1 otherwise. The script never decides approval.
set -euo pipefail

base="${1:?base spec}"
new="${2:?new spec}"
labels="${3-}"
oasdiff_version=v1.43.0

if command -v oasdiff >/dev/null 2>&1 && [ "$(oasdiff --version | awk '{print $3}')" = "${oasdiff_version#v}" ]; then
  oasdiff=(oasdiff)
else
  oasdiff=(go run "github.com/oasdiff/oasdiff@${oasdiff_version}")
fi

if "${oasdiff[@]}" breaking "$base" "$new" --fail-on ERR; then
  echo "openapi breaking-change check: OK"
  exit 0
fi

if grep -qx -- 'api-breaking-approved' <<<"$labels"; then
  echo "::warning::Breaking API change approved by the 'api-breaking-approved' label."
  exit 0
fi
echo "::error::Breaking API change without the 'api-breaking-approved' label. A breaking change needs a new version path and approval (api-guidelines, Compatibility)."
exit 1
