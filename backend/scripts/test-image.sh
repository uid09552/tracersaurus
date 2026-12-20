#!/usr/bin/env bash
# Image test for backend/Dockerfile (T1.16). Usage: test-image.sh <image>
#
# Checks: non-root user, no shell, no --dev-mode anywhere in the image
# configuration or the Dockerfile, `--help` works, and `serve` starts on a
# read-only root filesystem and answers /healthz.
set -euo pipefail

image="${1:?usage: test-image.sh <image>}"
here="$(cd "$(dirname "$0")" && pwd)"
failed=0
fail() { echo "FAIL: $*"; failed=1; }
pass() { echo "ok:   $*"; }

docker image inspect "$image" >/dev/null 2>&1 || { echo "FAIL: image $image not found"; exit 1; }

user="$(docker image inspect -f '{{.Config.User}}' "$image")"
case "$user" in
  "" | root | 0 | 0:*) fail "image runs as root (User='$user')" ;;
  *) pass "runs as non-root user $user" ;;
esac

# --dev-mode must never be reachable from the image defaults (AGENTS.md rule 10).
config="$(docker image inspect -f '{{json .Config.Entrypoint}} {{json .Config.Cmd}} {{json .Config.Env}} {{json .Config.Labels}}' "$image")"
if grep -qi 'dev-mode\|dev_mode' <<<"$config"; then
  fail "image configuration mentions dev mode: $config"
else
  pass "no dev mode in entry point, command, environment or labels"
fi
if grep -qi 'dev-mode\|dev_mode' "$here/../Dockerfile"; then
  fail "backend/Dockerfile mentions dev mode"
else
  pass "no dev mode in backend/Dockerfile"
fi

if docker run --rm --entrypoint /bin/sh "$image" -c true >/dev/null 2>&1; then
  fail "image contains /bin/sh"
else
  pass "no shell in the image"
fi

# Capture the output first: `grep -q` closing the pipe early makes docker fail under pipefail.
help_output="$(docker run --rm --read-only "$image" --help)" || help_output=""
if grep -q 'Usage: tracersaurus' <<<"$help_output"; then
  pass "--help prints usage"
else
  fail "--help does not print usage"
fi

# `serve` with the image defaults, read-only root filesystem, all capabilities dropped.
name="tracersaurus-image-test-$$"
trap 'docker rm -f "$name" >/dev/null 2>&1 || true' EXIT
docker run -d --name "$name" --read-only --cap-drop ALL --security-opt no-new-privileges \
  -p 127.0.0.1::8080 "$image" serve >/dev/null
port="$(docker port "$name" 8080/tcp | head -n1 | sed 's/.*://')"
healthy=0
for _ in $(seq 1 30); do
  if curl -fsS "http://127.0.0.1:${port}/healthz" >/dev/null 2>&1; then healthy=1; break; fi
  sleep 0.5
done
if [ "$healthy" -eq 1 ]; then
  pass "serve answers /healthz on a read-only root filesystem"
else
  fail "serve did not answer /healthz"; docker logs "$name" || true
fi

[ "$failed" -eq 0 ] && echo "image test: OK" || { echo "image test: FAILED"; exit 1; }
