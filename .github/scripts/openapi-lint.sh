#!/usr/bin/env bash
# Spectral lint of the API contract (task T1.7).
# Usage: openapi-lint.sh [SPEC]   (default api/openapi.yaml)
# Errors fail; the standard style warnings are printed and do not.
set -euo pipefail
cd "$(dirname "$0")/../.."
spec="${1:-api/openapi.yaml}"
exec npx --yes @stoplight/spectral-cli@6.17.1 lint "$spec" \
  --ruleset .github/openapi/spectral.yaml --fail-severity=error
