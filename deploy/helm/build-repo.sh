#!/usr/bin/env bash
# Builds the Helm repository in charts/ (packaged chart + index.yaml), so that
# Argo CD or `helm repo add` can point at it. The chart is pinned to a release.
#
#   deploy/helm/build-repo.sh VERSION BACKEND_DIGEST FRONTEND_DIGEST
#   e.g. deploy/helm/build-repo.sh 0.5.0 sha256:... sha256:...
#
# Environment: REPO_URL (default: raw.githubusercontent.com of this repository,
# main branch, folder charts), REGISTRY_PREFIX (default ghcr.io/uid09552), HELM.
# Existing packages stay in charts/; index.yaml is regenerated from all of them.
set -euo pipefail
[ $# -eq 3 ] || { sed -n '2,9p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
version="$1" backend="$2" frontend="$3"
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
helm="${HELM:-helm}"
url="${REPO_URL:-https://raw.githubusercontent.com/uid09552/tracersaurus/main/charts}"
prefix="${REGISTRY_PREFIX:-ghcr.io/uid09552}"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

cp -r "$here/tracersaurus" "$work/tracersaurus"
python3 "$here/pin-images.py" "$work/tracersaurus/values.yaml" "$prefix" "$version" "$backend" "$frontend"
mkdir -p "$repo/charts"
"$helm" package "$work/tracersaurus" --version "$version" --app-version "$version" --destination "$repo/charts"
"$helm" repo index "$repo/charts" --url "$url"
echo "charts/index.yaml written; add the repository with: helm repo add tracersaurus $url"
