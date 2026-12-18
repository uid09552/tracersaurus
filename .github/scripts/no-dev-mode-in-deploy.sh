#!/usr/bin/env bash
# REQ-DEV-009 (task T1.12): `--dev-mode` must not appear in any file that
# builds, deploys or runs a shared environment: Dockerfiles, compose files,
# Helm charts and Kubernetes manifests, CI workflows.
# Usage: no-dev-mode-in-deploy.sh [ROOT]   (default: repository root)
set -uo pipefail
root="${1:-$(cd "$(dirname "$0")/../.." && pwd)}"
cd "$root" || exit 2

mapfile -t files < <(
  find . \( -path ./node_modules -o -path '*/node_modules' -o -path ./.git -o -path '*/target' \) -prune -o \
    -type f \( -name 'Dockerfile*' -o -name '*.dockerfile' -o -name 'docker-compose*.y*ml' -o -name 'compose*.y*ml' \
      -o -path './.github/workflows/*' -o -path './deploy/*' -o -path './charts/*' -o -path './helm/*' -o -path './k8s/*' \) -print
)

bad=0
for f in "${files[@]}"; do
  # The one exemption: ADR 0008 amendment (local development compose file).
  [ "$f" = "./deploy/compose/compose.dev.yaml" ] && continue
  if grep -n -e '--dev-mode' -e 'dev_mode' -e 'DEV_MODE' "$f" >/tmp/dev-mode-hit.$$ 2>/dev/null; then
    sed "s|^|$f:|" /tmp/dev-mode-hit.$$
    bad=1
  fi
done
rm -f /tmp/dev-mode-hit.$$
if [ "$bad" -ne 0 ]; then
  echo "error: --dev-mode must never appear in Docker, Helm, compose, Kubernetes or CI deployment files (REQ-DEV-009)" >&2
  exit 1
fi
echo "ok: no --dev-mode in ${#files[@]} deployment files"
