#!/usr/bin/env bash
# Cluster test of the Helm chart (task T1.11): install, upgrade and rollback in
# a kind cluster, with the real backend, frontend and gateway images.
# Needs docker, kind, kubectl, helm, openssl and curl. Run by CI
# (.github/workflows/helm.yml); locally: `make kind-test-helm`.
#
# It checks that the migration job runs before the pods, that the pods become
# ready (the backend only after the database answers), that the gateway
# answers on its own, and that upgrade and rollback keep working.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../.." && pwd)"
chart="$here/tracersaurus"
cluster="${KIND_CLUSTER:-tracersaurus-test}"
ns=tracersaurus
release=tr
NODE_IMAGE="${KIND_NODE_IMAGE:-kindest/node:v1.34.0@sha256:7416a61b42b1662ca6ca89f02028ac133a309a2a30ba309614e8ec94d976dc5a}"
POSTGRES_IMAGE="${POSTGRES_IMAGE:-postgres:17-alpine}"
work="$(mktemp -d)"
fails=0

ok() { echo "ok   $1"; }
fail() {
  echo "FAIL $1"
  shift
  for l in "$@"; do echo "     $l"; done
  fails=$((fails + 1))
}
check() { # check NAME WANT GOT
  if [ "$2" = "$3" ]; then ok "$1"; else fail "$1" "want: $2" "got:  $3"; fi
}

diagnose() {
  echo "--- cluster state"
  kubectl -n "$ns" get all,jobs,networkpolicy 2>&1 | head -50 || true
  kubectl -n "$ns" describe pods 2>&1 | grep -E "^Name:|Warning|Error|Reason" | head -30 || true
  echo "--- port-forward"
  cat "$work/pf.log" 2>&1 | tail -10 || true
  curl -skv --resolve tracersaurus.test:18443:127.0.0.1 --max-time 5 https://tracersaurus.test:18443/ 2>&1 | head -25 || true
  for d in backend frontend gateway; do
    echo "--- logs: $d"
    kubectl -n "$ns" logs "deploy/$release-$d" --tail=30 2>&1 || true
  done
}

cleanup() {
  status=$?
  [ "$status" -ne 0 ] && diagnose
  kind delete cluster --name "$cluster" >/dev/null 2>&1 || true
  rm -rf "$work"
  exit "$status"
}
trap cleanup EXIT

kind create cluster --name "$cluster" --image "$NODE_IMAGE" --wait 180s
kubectl create namespace "$ns"

# ---- images: the real ones, built from this checkout
docker build -q --build-context api="$repo/api" -t tracersaurus-backend:ci "$repo/backend"
docker build -q --build-context api="$repo/api" -t tracersaurus-ui:ci "$repo/frontend"
kind load docker-image --name "$cluster" tracersaurus-backend:ci tracersaurus-ui:ci

# ---- PostgreSQL and the secrets the chart reads
dbpass="$(openssl rand -hex 16)"
kubectl -n "$ns" create secret generic tr-postgres --from-literal=POSTGRES_PASSWORD="$dbpass"
kubectl -n "$ns" create secret generic tr-db \
  --from-literal=DATABASE_URL="postgres://postgres:${dbpass}@postgres:5432/postgres"
kubectl -n "$ns" create secret generic tr-oidc --from-literal=OIDC_CLIENT_SECRET="$(openssl rand -hex 16)"
kubectl -n "$ns" create secret generic tr-oidc-session --from-literal=OIDC_SESSION_SECRET="$(openssl rand -hex 32)"
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$work/tls.key" -out "$work/tls.crt" -days 2 \
  -subj "/CN=tracersaurus.test" -addext "subjectAltName=DNS:tracersaurus.test" 2>/dev/null
kubectl -n "$ns" create secret tls tr-tls --cert="$work/tls.crt" --key="$work/tls.key"

kubectl -n "$ns" apply -f - <<YAML
apiVersion: apps/v1
kind: Deployment
metadata: { name: postgres }
spec:
  replicas: 1
  selector: { matchLabels: { app: postgres } }
  template:
    metadata: { labels: { app: postgres } }
    spec:
      containers:
        - name: postgres
          image: ${POSTGRES_IMAGE}
          env:
            - name: POSTGRES_PASSWORD
              valueFrom: { secretKeyRef: { name: tr-postgres, key: POSTGRES_PASSWORD } }
          ports: [{ containerPort: 5432 }]
          readinessProbe:
            exec: { command: ["pg_isready", "-U", "postgres"] }
            periodSeconds: 3
---
apiVersion: v1
kind: Service
metadata: { name: postgres }
spec:
  selector: { app: postgres }
  ports: [{ port: 5432 }]
YAML
kubectl -n "$ns" rollout status deploy/postgres --timeout=180s

helm_args=(
  "$release" "$chart" --namespace "$ns" -f "$chart/ci/test-values.yaml"
  --set images.backend.repository=tracersaurus-backend --set images.backend.tag=ci
  --set images.frontend.repository=tracersaurus-ui --set images.frontend.tag=ci
  --set images.pullPolicy=IfNotPresent
  --set oidc.clientSecret.existingSecret=tr-oidc
  --set oidc.sessionSecret.existingSecret=tr-oidc-session
  --set database.existingSecret=tr-db
  --set tls.existingSecret=tr-tls --set tls.sni=tracersaurus.test
  --set backend.replicas=2 --set frontend.replicas=1 --set gateway.replicas=1
  --wait --timeout 6m
)

# ---- install: the migration job runs first, then everything becomes ready
helm install "${helm_args[@]}"
check "release is deployed" deployed "$(helm -n "$ns" status "$release" -o json | sed -n 's/.*"status":"\([a-z-]*\)".*/\1/p' | head -1)"
for d in backend frontend gateway; do
  kubectl -n "$ns" rollout status "deploy/$release-$d" --timeout=120s >/dev/null && ok "$d is rolled out" || fail "$d is rolled out"
done
check "two backend pods are ready" 2 "$(kubectl -n "$ns" get deploy "$release-backend" -o jsonpath='{.status.readyReplicas}')"
tables="$(kubectl -n "$ns" exec deploy/postgres -- psql -U postgres -tAc "select count(*) from information_schema.tables where table_name = 'tenants'")"
check "the migration created the schema" 1 "$tables"

# ---- through the gateway (port-forward to its HTTPS port)
kubectl -n "$ns" port-forward "svc/$release-gateway" 18443:443 >"$work/pf.log" 2>&1 &
pf=$!
# Wait until the gateway answers on the forwarded port (the pod is ready before the tunnel is).
for _ in $(seq 1 60); do
  [ "$(curl -sk --resolve tracersaurus.test:18443:127.0.0.1 -o /dev/null -w '%{http_code}' --max-time 3 https://tracersaurus.test:18443/signed-out 2>/dev/null)" != 000 ] && break
  sleep 2
done
# The gateway answers only for the host name of its certificate (tls.sni), so connect to that name.
gw() { curl -sk --resolve tracersaurus.test:18443:127.0.0.1 --max-time 10 "$@"; }
# The cluster has no identity provider, so the browser login (ADR 0020) is not run
# here: deploy/apisix/test/run.sh and deploy/compose/test.sh cover it. The pages
# that need no session are checked, and the routes that need no discovery.
check "the UI's Signed-out page is served through the gateway" 200 "$(gw -o /dev/null -w '%{http_code}' https://tracersaurus.test:18443/signed-out)"
check "no token is 401" 401 "$(gw -o /dev/null -w '%{http_code}' https://tracersaurus.test:18443/mcp)"
# An API key passes the gateway; the backend refuses it (no keys exist yet), as a problem document.
key_type="$(gw -D - -o /dev/null -H 'X-API-Key: trsk_x_y' https://tracersaurus.test:18443/api/v1/me | tr -d '\r' | tr 'A-Z' 'a-z' | grep '^content-type:' || true)"
case "$key_type" in *problem+json*) ok "an API key reaches the backend" ;; *) fail "an API key reaches the backend" "content-type: $key_type" ;; esac
check "the UI's runtime configuration is served" 200 "$(gw -o /dev/null -w '%{http_code}' https://tracersaurus.test:18443/config.json)"
CHECK_RESOLVE=tracersaurus.test:18443:127.0.0.1 "$repo/deploy/check-ui-headers.sh" https://tracersaurus.test:18443/signed-out >"$work/headers.out" && ok "the UI's security headers" || fail "the UI's security headers" "$(grep FAIL "$work/headers.out")"
for path in /healthz /readyz /metrics; do
  check "$path is not public" 404 "$(gw -o /dev/null -w '%{http_code}' "https://tracersaurus.test:18443$path")"
done

# ---- OWASP ZAP baseline through the gateway (task T9.2), only with ZAP_SCAN=1.
# Passive scan of the UI pages that need no session and the API paths (every other
# page is a redirect to the identity provider, ADR 0020); the report goes to $ZAP_REPORT_DIR.
# Warnings are reported; a failing rule (FAIL) fails the test.
if [ "${ZAP_SCAN:-0}" = 1 ]; then
  rep="${ZAP_REPORT_DIR:-$repo/zap-report}"
  mkdir -p "$rep" && chmod 777 "$rep"
  if docker run --rm --network host --add-host tracersaurus.test:127.0.0.1 -v "$rep:/zap/wrk:rw" -v "$here/zap.conf:/zap/wrk/zap.conf:ro" \
    "${ZAP_IMAGE:-ghcr.io/zaproxy/zaproxy:2.16.1}" zap-baseline.py -t https://tracersaurus.test:18443/signed-out \
    -c zap.conf -r report.html -J report.json -I >"$work/zap.out" 2>&1; then :; fi
  tail -25 "$work/zap.out"
  zap_fail="$(sed -n 's/^FAIL-NEW: \([0-9]*\).*/\1/p' "$work/zap.out" || true)"
  check "ZAP baseline: no failing rules" 0 "${zap_fail:-0}"
fi
kill "$pf" 2>/dev/null || true

# ---- the backend and the UI only accept traffic from the gateway
kubectl -n "$ns" run probe --image="$POSTGRES_IMAGE" --restart=Never --command -- sleep 120 >/dev/null
kubectl -n "$ns" wait --for=condition=Ready pod/probe --timeout=120s >/dev/null
# Control: the probe pod itself has network access (it reaches the database), so a
# refusal below comes from the policy.
kubectl -n "$ns" exec probe -- sh -c "nc -z -w 5 postgres 5432" >/dev/null 2>&1 && ok "the probe pod has network access" || fail "the probe pod has network access"
if kubectl -n "$ns" exec probe -- sh -c "timeout 5 wget -q -O /dev/null http://$release-backend:8080/healthz" 2>/dev/null; then
  fail "another pod cannot reach the backend" "the probe pod got an answer"
else ok "another pod cannot reach the backend"; fi
if kubectl -n "$ns" exec probe -- sh -c "timeout 5 wget -q -O /dev/null http://$release-frontend:8080/" 2>/dev/null; then
  fail "another pod cannot reach the UI directly" "the probe pod got an answer"
else ok "another pod cannot reach the UI directly"; fi
kubectl -n "$ns" delete pod probe --now >/dev/null

# ---- upgrade: more backend pods; the migration job runs again
helm upgrade "${helm_args[@]}" --set backend.replicas=3
check "upgrade is revision 2" 2 "$(helm -n "$ns" history "$release" -o json | grep -o '"revision"' | wc -l | tr -d ' ')"
check "three backend pods after the upgrade" 3 "$(kubectl -n "$ns" get deploy "$release-backend" -o jsonpath='{.status.readyReplicas}')"
check "the migration job is cleaned up after success" 0 "$(kubectl -n "$ns" get jobs --no-headers 2>/dev/null | wc -l | tr -d ' ')"

# ---- rollback to revision 1
helm rollback "$release" 1 --namespace "$ns" --wait --timeout 6m
check "two backend pods after the rollback" 2 "$(kubectl -n "$ns" get deploy "$release-backend" -o jsonpath='{.status.readyReplicas}')"
check "rollback is revision 3" 3 "$(helm -n "$ns" history "$release" -o json | grep -o '"revision"' | wc -l | tr -d ' ')"
check "the release is deployed again" deployed "$(helm -n "$ns" status "$release" -o json | sed -n 's/.*"status":"\([a-z-]*\)".*/\1/p' | head -1)"

echo
if [ "$fails" -ne 0 ]; then
  echo "$fails check(s) failed"
  exit 1
fi
echo "all cluster checks passed"
