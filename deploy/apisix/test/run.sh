#!/usr/bin/env bash
# Integration test for the gateway (task T1.18, ADR 0013): starts APISIX in
# standalone mode with deploy/apisix/*.yaml in front of a stub backend, a stub
# frontend and a stub identity provider, and checks what the gateway does.
# Needs docker, openssl, curl and python3. Containers use the host network
# (ports 9080, 9443, 9091, 18080 to 18082).
#   deploy/apisix/test/run.sh        # runs the checks, then removes everything
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
conf="$(cd "$here/.." && pwd)"
repo="$(cd "$here/../../.." && pwd)"
work="$(mktemp -d)"
suffix="$$"
APISIX_IMAGE="${APISIX_IMAGE:-apache/apisix:3.21.0-debian@sha256:1741a8e1186e5c39ea10e6b4fb3e682534d1705efb8328195de5b41ad0657380}"
# The stand-ins reuse the image the UI is built on.
STUB_IMAGE="${STUB_IMAGE:-$(sed -n 's/^FROM \(nginxinc\/nginx-unprivileged[^ ]*\).*/\1/p' "$repo/frontend/Dockerfile" | head -1)}"
GW="https://localhost:9443"
UI_ORIGIN="https://tracersaurus.test"
ISSUER="http://127.0.0.1:18081/realm"
AUDIENCE="tracersaurus"
containers=()
fails=0

cleanup() {
  for c in "${containers[@]}"; do docker rm -f "$c" >/dev/null 2>&1; done
  [ -n "$work" ] && rm -rf "$work"
}
trap cleanup EXIT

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
contains() { # contains NAME NEEDLE HAYSTACK
  case "$3" in *"$2"*) ok "$1" ;; *) fail "$1" "missing: $2" "in: ${3:0:300}" ;; esac
}
lacks() { # lacks NAME NEEDLE HAYSTACK
  case "$3" in *"$2"*) fail "$1" "found: $2" "in: ${3:0:300}" ;; *) ok "$1" ;; esac
}
status() { curl -sk -o /dev/null -w '%{http_code}' --max-time 10 "$@"; }
lower() { tr 'A-Z' 'a-z'; }

if grep -q '^global_rules:' "$conf/apisix.yaml"; then
  fail "gateway configuration has no global rules"
else
  ok "gateway configuration has no global rules"
fi

b64url() { openssl base64 -A | tr '+/' '-_' | tr -d '='; }
# jwt KEYFILE ISSUER AUDIENCE EXPIRY_OFFSET_SECONDS [ALG]
jwt() {
  local key="$1" iss="$2" aud="$3" off="$4" alg="${5:-RS256}" now head claims sig
  now="$(date +%s)"
  head="$(printf '{"alg":"%s","typ":"JWT","kid":"test-key"}' "$alg" | b64url)"
  claims="$(printf '{"iss":"%s","aud":"%s","sub":"sub-1","exp":%d,"iat":%d}' "$iss" "$aud" $((now + off)) "$now" | b64url)"
  if [ "$alg" = none ]; then echo "$head.$claims."; return; fi
  sig="$(printf '%s.%s' "$head" "$claims" | openssl dgst -sha256 -sign "$key" | b64url)"
  echo "$head.$claims.$sig"
}

# ---- fixtures: keys, certificate, identity provider documents
openssl genrsa -out "$work/idp.pem" 2048 2>/dev/null
openssl genrsa -out "$work/other.pem" 2048 2>/dev/null
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$work/tls.key" -out "$work/tls.crt" -days 2 \
  -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost" 2>/dev/null
modulus="$(openssl rsa -in "$work/idp.pem" -noout -modulus 2>/dev/null | sed 's/Modulus=//')"
n="$(python3 -c "import base64,sys;print(base64.urlsafe_b64encode(bytes.fromhex(sys.argv[1])).decode().rstrip('='))" "$modulus")"
mkdir -p "$work/idp/realm/.well-known"
cat >"$work/idp/realm/.well-known/openid-configuration" <<JSON
{"issuer":"$ISSUER","jwks_uri":"$ISSUER/jwks","authorization_endpoint":"$ISSUER/auth","token_endpoint":"$ISSUER/token","id_token_signing_alg_values_supported":["RS256"],"subject_types_supported":["public"],"response_types_supported":["code"]}
JSON
cat >"$work/idp/realm/jwks" <<JSON
{"keys":[{"kty":"RSA","kid":"test-key","use":"sig","alg":"RS256","n":"$n","e":"AQAB"}]}
JSON
cat >"$work/idp.conf" <<'NGINX'
worker_processes 1;
pid /tmp/nginx.pid;
error_log /dev/stderr warn;
events { worker_connections 64; }
http {
  access_log off;
  default_type application/json;
  client_body_temp_path /tmp/c; proxy_temp_path /tmp/p; fastcgi_temp_path /tmp/f; uwsgi_temp_path /tmp/u; scgi_temp_path /tmp/s;
  server { listen 18081; root /srv/idp; location / { try_files $uri =404; } }
}
NGINX
chmod -R a+rX "$work/idp" "$work/idp.conf"

start() { # start NAME DOCKER_ARGS...
  local name="tracersaurus-gw-test-$suffix-$1"
  shift
  containers+=("$name")
  docker run -d --name "$name" --network host "$@" >/dev/null || {
    echo "cannot start $name"
    exit 2
  }
}

start stub -v "$here/stub-backend.conf:/etc/nginx/nginx.conf:ro" "$STUB_IMAGE"
start idp -v "$work/idp.conf:/etc/nginx/nginx.conf:ro" -v "$work/idp:/srv/idp:ro" "$STUB_IMAGE"
# The gateway runs as it does in Kubernetes (deploy/helm): unprivileged, no
# capabilities, read-only root file system. Its conf/ and logs/ are writable
# directories; conf/ starts as a copy of the image's plus the two files.
mkdir -p "$work/conf" "$work/logs" "$work/tmp"
chmod 777 "$work/conf" "$work/logs" "$work/tmp"
docker run --rm --user 636:636 --read-only --cap-drop ALL \
  -v "$work/conf:/work/conf" -v "$conf:/etc/apisix-config:ro" "$APISIX_IMAGE" \
  sh -c 'cp -R /usr/local/apisix/conf/. /work/conf/ && cp /etc/apisix-config/config.yaml /work/conf/config.yaml && cp /etc/apisix-config/apisix.yaml /work/conf/apisix.yaml' ||
  { echo "cannot prepare the gateway configuration"; exit 2; }
start gateway --user 636:636 --read-only --cap-drop ALL --security-opt no-new-privileges \
  -v "$work/conf:/usr/local/apisix/conf" -v "$work/logs:/usr/local/apisix/logs" -v "$work/tmp:/tmp" \
  $(for d in client_body proxy fastcgi uwsgi scgi; do printf -- "--tmpfs /usr/local/apisix/%s_temp:uid=636,gid=636,mode=700 " "$d"; done) \
  -e BACKEND_ADDR=127.0.0.1:18080 -e FRONTEND_ADDR=127.0.0.1:18082 -e UI_ORIGIN="$UI_ORIGIN" \
  -e OIDC_ISSUER="$ISSUER" -e OIDC_DISCOVERY_URL="$ISSUER/.well-known/openid-configuration" -e OIDC_AUDIENCE="$AUDIENCE" -e OIDC_CLIENT_SECRET=test-secret \
  -e TLS_SNI=localhost -e TLS_CERT="$(cat "$work/tls.crt")" -e TLS_KEY="$(cat "$work/tls.key")" \
  "$APISIX_IMAGE"

gateway="tracersaurus-gw-test-$suffix-gateway"
for _ in $(seq 1 60); do
  [ "$(status "$GW/api/v1/me")" != 000 ] && break
  sleep 1
done
sleep 2

good="$(jwt "$work/idp.pem" "$ISSUER" "$AUDIENCE" 600)"
api="$GW/api/v1/me"

# ---- authentication at the gateway
check "no token is 401" 401 "$(status "$api")"
check "garbage token is 401" 401 "$(status -H 'Authorization: Bearer not-a-jwt' "$api")"
check "non-bearer scheme is 401" 401 "$(status -H 'Authorization: Basic Zm9vOmJhcg==' "$api")"
check "expired token is 401" 401 "$(status -H "Authorization: Bearer $(jwt "$work/idp.pem" "$ISSUER" "$AUDIENCE" -3600)" "$api")"
# The pre-check answers 403 for a token that is valid but meant for another audience.
aud_status="$(status -H "Authorization: Bearer $(jwt "$work/idp.pem" "$ISSUER" other-audience 600)" "$api")"
case "$aud_status" in 401 | 403) ok "wrong audience is rejected ($aud_status)" ;; *) fail "wrong audience is rejected" "got: $aud_status" ;; esac
check "wrong issuer is 401" 401 "$(status -H "Authorization: Bearer $(jwt "$work/idp.pem" http://evil.example/realm "$AUDIENCE" 600)" "$api")"
check "token signed by another key is 401" 401 "$(status -H "Authorization: Bearer $(jwt "$work/other.pem" "$ISSUER" "$AUDIENCE" 600)" "$api")"
check "alg none is 401" 401 "$(status -H "Authorization: Bearer $(jwt "$work/idp.pem" "$ISSUER" "$AUDIENCE" 600 none)" "$api")"
check "the same holds for /mcp" 401 "$(status "$GW/mcp")"

# ---- what reaches the backend
answer="$(curl -sk --max-time 10 -H "Authorization: Bearer $good" \
  -H 'X-User-Id: forged' -H 'X-Tenant: forged' -H 'X-Forwarded-User: forged' -H 'X-Userinfo: forged' "$api")"
contains "a valid token reaches the backend" '"stub":"backend"' "$answer"
contains "the token is passed on for the backend to validate" "Bearer $good" "$answer"
contains "a forged X-User-Id is removed" '"x_user_id":""' "$answer"
contains "a forged X-Tenant is removed" '"x_tenant":""' "$answer"
contains "a forged X-Forwarded-User is removed" '"x_forwarded_user":""' "$answer"
contains "a forged X-Userinfo is removed" '"x_userinfo":""' "$answer"
contains "a request id is set" '"request_id":"' "$answer"
lacks "the request id is not empty" '"request_id":""' "$answer"

key_answer="$(curl -sk --max-time 10 -H 'X-API-Key: trsk_abc_secret' -H 'X-User-Id: forged' -H 'X-Tenant: forged' "$api")"
contains "an API key reaches the backend without a token" '"api_key":"trsk_abc_secret"' "$key_answer"
contains "an API key request has no forged user" '"x_user_id":""' "$key_answer"
contains "an API key request has no forged tenant" '"x_tenant":""' "$key_answer"
check "an API key reaches /mcp" 200 "$(status -H 'X-API-Key: trsk_abc_secret' "$GW/mcp")"
check "an empty API key does not skip the token check" 401 "$(status -H 'X-API-Key:' "$api")"

# ---- routing
check "the UI is served without a token" 200 "$(status "$GW/")"
for path in /healthz /readyz /metrics; do
  check "$path is not public" 404 "$(status "$GW$path")"
done
check "http is redirected to https" 301 "$(curl -s -o /dev/null -w '%{http_code}' --max-time 10 http://localhost:9080/api/v1/me)"
redirect_headers="$(curl -s -D - -o /dev/null --max-time 10 http://localhost:9080/api/v1/me | tr -d '\r' | lower)"
contains "http redirects to public HTTPS port 443" "location: https://localhost/api/v1/me" "$redirect_headers"
check "http API-key requests are redirected" 301 "$(status -H 'X-API-Key: trsk_test' http://localhost:9080/api/v1/me)"
for path in / /mcp /healthz /readyz /metrics; do
  check "http $path is redirected" 301 "$(status "http://localhost:9080$path")"
done

# ---- headers, CORS, limits
headers="$(curl -sk -D - -o /dev/null --max-time 10 -H "Authorization: Bearer $good" "$api" | tr -d '\r' | lower)"
contains "HSTS on API answers" "strict-transport-security: max-age=31536000" "$headers"
contains "nosniff on API answers" "x-content-type-options: nosniff" "$headers"
contains "no-referrer on API answers" "referrer-policy: no-referrer" "$headers"
contains "CSP on API answers" "content-security-policy: default-src 'none'" "$headers"
contains "the request id is in the response" "x-request-id:" "$headers"

cors_ok="$(curl -sk -D - -o /dev/null --max-time 10 -H "Origin: $UI_ORIGIN" -H "Authorization: Bearer $good" "$api" | tr -d '\r' | lower)"
contains "CORS allows the UI origin" "access-control-allow-origin: $UI_ORIGIN" "$cors_ok"
cors_bad="$(curl -sk -D - -o /dev/null --max-time 10 -H "Origin: https://evil.example" -H "Authorization: Bearer $good" "$api" | tr -d '\r' | lower)"
lacks "CORS does not allow another origin" "access-control-allow-origin: https://evil.example" "$cors_bad"
lacks "CORS is never a wildcard" "access-control-allow-origin: *" "$cors_bad"

head -c 1100000 /dev/zero >"$work/big"
check "a body over 1 MiB is 413" 413 "$(status -X POST -H "Authorization: Bearer $good" -H 'Content-Type: application/json' --data-binary @"$work/big" "$GW/api/v1/projects")"

# 300 requests at once with one API key: the excess beyond the burst gets 429.
limited="$(seq 1 300 | xargs -P 60 -I{} curl -sk -o /dev/null -w '%{http_code}\n' --max-time 20 \
  -H 'X-API-Key: trsk_flood_secret' "$api" | grep -c '^429$')"
if [ "$limited" -gt 0 ]; then ok "a flood with one API key is rate limited ($limited of 300 got 429)"; else fail "rate limit" "no 429 in 300 parallel requests"; fi

# ---- metrics and configuration errors
metrics="$(curl -s --max-time 10 http://localhost:9091/apisix/prometheus/metrics | head -c 3000)"
contains "Prometheus metrics are exported on their own port" "apisix_" "$metrics"
check "the gateway has no Admin API" 000 "$(status "http://localhost:9180/apisix/admin/routes")"
log="$(docker logs "$gateway" 2>&1)"
lacks "no configuration or schema errors in the log" "failed to check item data" "$log"
lacks "no routes rejected" "failed to load" "$log"
# Rejected tokens are logged as errors of their request; an error without a
# request is a start-up or configuration problem.
errors="$(echo "$log" | grep -F "[error]" | grep -v ', request: ' | head -5)"
if [ -z "$errors" ]; then ok "no configuration errors in the log"; else fail "errors in the log" "$errors"; fi

echo
if [ "$fails" -ne 0 ]; then
  echo "$fails check(s) failed"
  echo "--- gateway log"
  echo "$log" | tail -30
  exit 1
fi
echo "all gateway checks passed"
