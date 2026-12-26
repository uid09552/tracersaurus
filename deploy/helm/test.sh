#!/usr/bin/env bash
# Static checks of the Helm chart (task T1.11): lint, render, kubeconform, and
# the security rules every rendered workload must keep. No cluster needed.
# Uses `helm` and `kubeconform` if installed, otherwise their container images.
#   deploy/helm/test.sh
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
chart="$here/tracersaurus"
values="$chart/ci/test-values.yaml"
HELM_IMAGE="${HELM_IMAGE:-alpine/helm:3.19.0}"
KUBE_VERSION="${KUBE_VERSION:-1.34.0}"
fails=0

ok() { echo "ok   $1"; }
fail() { echo "FAIL $1"; shift; for l in "$@"; do echo "     $l"; done; fails=$((fails + 1)); }

helm_() {
  if command -v helm >/dev/null 2>&1; then helm "$@"; else
    docker run --rm -v "$here:/deploy:ro" "$HELM_IMAGE" "$@"
  fi
}
# Paths for the container variant: the chart is /deploy/tracersaurus.
if command -v helm >/dev/null 2>&1; then c="$chart"; v="$values"; else c=/deploy/tracersaurus; v=/deploy/tracersaurus/ci/test-values.yaml; fi

# 1. The gateway files in the chart are copies of deploy/apisix (Helm cannot read outside the chart).
for f in config.yaml apisix.yaml; do
  if cmp -s "$here/../apisix/$f" "$chart/files/apisix/$f"; then ok "gateway file $f is in sync"; else
    fail "gateway file $f differs from deploy/apisix/$f" "copy it: cp deploy/apisix/$f deploy/helm/tracersaurus/files/apisix/$f"
  fi
done

# 2. lint
if out="$(helm_ lint "$c" -f "$v" --strict 2>&1)"; then ok "helm lint"; else fail "helm lint" "$out"; fi

# 3. render
rendered="$(helm_ template release "$c" -f "$v" --namespace test 2>/tmp/helm-template.err)" || { fail "helm template" "$(cat /tmp/helm-template.err)"; echo "$fails check(s) failed"; exit 1; }
ok "helm template"

# 4. a chart test fails if any template contains the dev mode flag (REQ-DEV-009)
# (The pattern is spelled in pieces so that this file does not contain the flag
# itself; the header `X-Tracersaurus-Dev-Mode`, which the gateway strips, is not the flag.)
flag='--dev''-mode|--dev''-role|dev_''mode|DEV_''MODE'
if grep -qE -- "$flag" <<<"$rendered" || grep -rqE -- "$flag" "$chart"; then
  fail "no dev mode flag in any template or value"
else ok "no dev mode flag in any template or value"; fi

# 5. required values: rendering without them must fail, not guess
for key in oidc.issuer oidc.audience oidc.clientSecret.existingSecret oidc.sessionSecret.existingSecret database.existingSecret ui.origin tls.existingSecret tls.sni; do
  if helm_ template release "$c" -f "$v" --set "$key=" >/dev/null 2>&1; then fail "missing $key is refused" "rendered without $key"; else ok "missing $key is refused"; fi
done

# 6. no secret values in the chart: every credential is a secretKeyRef
if grep -nE '^\s*(DATABASE_URL|OIDC_CLIENT_SECRET|OIDC_SESSION_SECRET|TLS_KEY)\s*:|value:\s*"?postgres(ql)?://' <<<"$rendered" | grep -v secretKeyRef >/dev/null 2>&1; then
  fail "a credential has a literal value"
else ok "no literal credentials"; fi
[ "$(grep -c 'secretKeyRef:' <<<"$rendered")" -eq 7 ] && ok "seven secret references (database three times, client secret, session secret, TLS certificate and key)" || fail "unexpected number of secret references" "$(grep -c 'secretKeyRef:' <<<"$rendered")"

# 6b. webhooks (ADR 0028): off by default; with hosts, every command that reads
# the configuration gets the same settings, and the key only from a Secret.
if grep -q 'TRACERSAURUS_WEBHOOK_' <<<"$rendered"; then fail "webhooks are off by default"; else ok "webhooks are off by default"; fi
hooks=(--set 'webhooks.allowedHosts={hooks.example.com,*.example.org}' --set 'webhooks.privateHosts={relay.internal}')
if helm_ template release "$c" -f "$v" "${hooks[@]}" >/dev/null 2>&1; then fail "webhook hosts without a signing key Secret are refused"; else ok "webhook hosts without a signing key Secret are refused"; fi
if with_hooks="$(helm_ template release "$c" -f "$v" "${hooks[@]}" --set webhooks.signingKey.existingSecret=tracersaurus-webhooks 2>/dev/null)"; then
  for name in ALLOWED_HOSTS PRIVATE_HOSTS SIGNING_KEY; do
    got="$(grep -c "name: TRACERSAURUS_WEBHOOK_$name\$" <<<"$with_hooks")"
    if [ "$got" = 3 ]; then ok "backend, worker and migration get webhook $name"; else fail "backend, worker and migration get webhook $name" "want 3, got $got"; fi
  done
  if [ "$(grep -c 'value: "hooks.example.com,\*.example.org"' <<<"$with_hooks")" = 3 ]; then ok "the webhook hosts are passed as a list"; else fail "the webhook hosts are passed as a list"; fi
  if [ "$(grep -A3 'name: TRACERSAURUS_WEBHOOK_SIGNING_KEY' <<<"$with_hooks" | grep -c 'name: "\?tracersaurus-webhooks"\?$')" = 3 ]; then ok "the webhook signing key comes from the Secret"; else fail "the webhook signing key comes from the Secret"; fi
else fail "rendering with webhooks"; fi

# 7. every workload keeps the security context (counts: 6 containers, 5 pods)
count() { grep -c -- "$1" <<<"$rendered"; }
expect() { # expect NAME PATTERN WANT
  local got; got="$(count "$2")"
  if [ "$got" = "$3" ]; then ok "$1 ($got)"; else fail "$1" "want $3, got $got of: $2"; fi
}
expect "every pod runs as non-root" 'runAsNonRoot: true' 5
expect "every container has a read-only root file system" 'readOnlyRootFilesystem: true' 6
expect "no container can gain privileges" 'allowPrivilegeEscalation: false' 6
expect "every container drops all capabilities" 'drop: \["ALL"\]' 6
expect "every pod uses the runtime default seccomp profile" 'type: RuntimeDefault' 5
expect "every container has resource limits" '^ *limits:' 6
expect "no pod mounts a service account token" 'automountServiceAccountToken: false' 5
expect "backend, frontend and gateway have liveness probes" 'livenessProbe:' 3
expect "backend, frontend and gateway have readiness probes" 'readinessProbe:' 3
expect "the backend probes /healthz and /readyz" 'path: /\(healthz\|readyz\)' 2
expect "the migration runs before install and upgrade" 'helm.sh/hook": pre-install,pre-upgrade' 1
expect "the backend and the UI accept traffic only from the gateway" 'Only the gateway may reach' 2
expect "a budget keeps one pod of each replicated component up during a drain" 'kind: PodDisruptionBudget' 3
if helm_ template release "$c" -f "$v" --set backend.replicas=0 >/dev/null 2>&1; then fail "the values schema refuses zero backend replicas"; else ok "the values schema refuses zero backend replicas"; fi
if grep -q 'kind: PodDisruptionBudget' < <(helm_ template release "$c" -f "$v" --set podDisruptionBudget.enabled=false); then fail "budgets can be switched off"; else ok "budgets can be switched off"; fi
if grep -qE 'privileged: true|hostNetwork: true|hostPath:|:latest' <<<"$rendered"; then fail "no privileged, host network, host path or :latest"; else ok "no privileged, host network, host path or :latest"; fi

# 8. kubeconform, strict, against the Kubernetes API schemas. The release
# binary is checked against a pinned checksum (images on ghcr.io are not
# reachable from every network).
kubeconform_bin() {
  if command -v kubeconform >/dev/null 2>&1; then echo kubeconform; return; fi
  local dir="${XDG_CACHE_HOME:-/tmp}/tracersaurus-kubeconform-0.7.0"
  if [ ! -x "$dir/kubeconform" ]; then
    mkdir -p "$dir" && curl -fsSL -o "$dir/kc.tgz" \
      https://github.com/yannh/kubeconform/releases/download/v0.7.0/kubeconform-linux-amd64.tar.gz &&
      echo "c31518ddd122663b3f3aa874cfe8178cb0988de944f29c74a0b9260920d115d3  $dir/kc.tgz" | sha256sum -c --quiet - &&
      tar -xzf "$dir/kc.tgz" -C "$dir" kubeconform || return 1
  fi
  echo "$dir/kubeconform"
}
if kc="$(kubeconform_bin)"; then
  if out="$(printf '%s\n' "$rendered" | "$kc" -strict -summary -kubernetes-version "$KUBE_VERSION" - 2>&1)"; then ok "kubeconform: $(tail -1 <<<"$out")"; else fail "kubeconform" "$out"; fi
else fail "kubeconform is not available"; fi

# 9. the release pins both images by tag and digest (the release workflow runs the same script)
d1="sha256:$(printf 'a%.0s' $(seq 64))"; d2="sha256:$(printf 'b%.0s' $(seq 64))"
if command -v helm >/dev/null 2>&1; then
  pin="$(mktemp -d)"; cp -r "$chart" "$pin/tracersaurus"
  if "$here/pin-images.py" "$pin/tracersaurus/values.yaml" ghcr.io/example 0.1.0 "$d1" "$d2"; then
    pinned="$(helm template release "$pin/tracersaurus" -f "$pin/tracersaurus/ci/test-values.yaml")"
    if grep -q "ghcr.io/example/tracersaurus-backend:0.1.0@$d1" <<<"$pinned" && grep -q "ghcr.io/example/tracersaurus-ui:0.1.0@$d2" <<<"$pinned"; then ok "a release pins the images by tag and digest"; else fail "a release pins the images by tag and digest"; fi
  else fail "pin-images.py refused valid input"; fi
  if "$here/pin-images.py" "$pin/tracersaurus/values.yaml" ghcr.io/example 0.1.0 sha256:short "$d2" 2>/dev/null; then fail "a short digest is refused"; else ok "a short digest is refused"; fi
  rm -rf "$pin"
else
  echo "skip a release pins the images (needs a local helm binary)"
fi

echo
if [ "$fails" -ne 0 ]; then echo "$fails check(s) failed"; exit 1; fi
echo "all chart checks passed"
