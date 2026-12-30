#!/usr/bin/env bash
# Integration test for the gateway (task T1.18, ADR 0013, ADR 0020): starts APISIX
# in standalone mode with deploy/apisix/*.yaml in front of a stub backend, a stub
# frontend and a stub identity provider (stub-idp.py, a real authorization code
# flow), and checks what the gateway does, including the browser login.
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
# The browser login's confidential client; another id than the audience, as with Auth0.
CLIENT_ID="tracersaurus-gateway"
CLIENT_SECRET="test-secret"
SESSION_SECRET="test-session-secret-0123456789abcdef"
ACCESS_TTL=45 # seconds; the gateway renews 30 seconds before expiry
containers=()
idp_pid=""
fails=0

cleanup() {
  for c in "${containers[@]}"; do docker rm -f "$c" >/dev/null 2>&1; done
  [ -n "$idp_pid" ] && kill "$idp_pid" 2>/dev/null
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
cat >"$work/jwks.json" <<JSON
{"keys":[{"kty":"RSA","kid":"test-key","use":"sig","alg":"RS256","n":"$n","e":"AQAB"}]}
JSON
# The identity provider runs on the host; the containers share its network.
python3 -I "$here/stub-idp.py" 18081 "$ISSUER" "$work/idp.pem" "$work/jwks.json" \
  "$CLIENT_ID" "$CLIENT_SECRET" "$AUDIENCE" "$ACCESS_TTL" &
idp_pid=$!
idp_stats() { curl -s --max-time 5 "$ISSUER/stats"; }
stat() { idp_stats | python3 -c "import json,sys;print(json.load(sys.stdin)['$1'])"; }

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
# The gateway runs as it does in Kubernetes (deploy/helm): unprivileged, no
# capabilities, read-only root file system. Its conf/ and logs/ are writable
# directories; conf/ starts as a copy of the image's plus the two files. The
# private work directory keeps its copied directories writable for host cleanup.
mkdir -p "$work/conf" "$work/logs" "$work/tmp"
chmod 777 "$work/conf" "$work/logs" "$work/tmp"
docker run --rm --user 636:636 --read-only --cap-drop ALL \
  -v "$work/conf:/work/conf" -v "$conf:/etc/apisix-config:ro" "$APISIX_IMAGE" \
  sh -c 'cp -R /usr/local/apisix/conf/. /work/conf/ && find /work/conf -mindepth 1 -type d -exec chmod a+rwx {} + && cp /etc/apisix-config/config.yaml /work/conf/config.yaml && cp /etc/apisix-config/apisix.yaml /work/conf/apisix.yaml' ||
  { echo "cannot prepare the gateway configuration"; exit 2; }
start gateway --user 636:636 --read-only --cap-drop ALL --security-opt no-new-privileges \
  -v "$work/conf:/usr/local/apisix/conf" -v "$work/logs:/usr/local/apisix/logs" -v "$work/tmp:/tmp" \
  $(for d in client_body proxy fastcgi uwsgi scgi; do printf -- "--tmpfs /usr/local/apisix/%s_temp:uid=636,gid=636,mode=700 " "$d"; done) \
  -e BACKEND_ADDR=127.0.0.1:18080 -e FRONTEND_ADDR=127.0.0.1:18082 -e UI_ORIGIN="$UI_ORIGIN" \
  -e OIDC_ISSUER="$ISSUER" -e OIDC_DISCOVERY_URL="$ISSUER/.well-known/openid-configuration" -e OIDC_AUDIENCE="$AUDIENCE" \
  -e OIDC_CLIENT_ID="$CLIENT_ID" -e OIDC_CLIENT_SECRET="$CLIENT_SECRET" -e OIDC_SCOPE="openid profile" \
  -e OIDC_REDIRECT_URI="$GW/auth/callback" -e OIDC_POST_LOGOUT_REDIRECT_URI="$GW/signed-out" \
  -e OIDC_SESSION_SECRET="$SESSION_SECRET" \
  -e TLS_SNI=localhost -e TLS_CERT="$(cat "$work/tls.crt")" -e TLS_KEY="$(cat "$work/tls.key")" \
  "$APISIX_IMAGE"

gateway="tracersaurus-gw-test-$suffix-gateway"
wait_gateway() {
  for _ in $(seq 1 60); do
    [ "$(status "$GW/api/v1/me")" != 000 ] && break
    sleep 1
  done
  sleep 2
}
wait_gateway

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
check "the UI asks for a login without a session" 302 "$(status "$GW/")"
check "the Signed-out page needs no session" 200 "$(status "$GW/signed-out")"
check "the runtime configuration needs no session" 200 "$(status "$GW/config.json")"
check "a build file needs no session" 200 "$(status "$GW/main-ABCDEFGH.js")"
check "a lazy chunk needs no session" 200 "$(status "$GW/chunk--LNGnW3j.js")"
check "another file is behind the login" 302 "$(status "$GW/index.html")"
check "the API documentation is behind the login" 302 "$(status "$GW/swagger/")"
check "and so is the contract" 302 "$(status "$GW/swagger/openapi.yaml")"
for path in /healthz /readyz /metrics; do
  check "$path is not public" 404 "$(status "$GW$path")"
done
# ---- browser login (ADR 0020, REQ-AUTH-020 to 028)
jar="$work/cookies"
hdr() { tr -d '\r' | lower; }
loc() { grep '^location:' | head -1 | cut -d' ' -f2-; }
raw_location() { tr -d '\r' | grep -i '^location:' | head -1 | cut -d' ' -f2-; }
curl -sk -c "$jar" -b "$jar" -D "$work/first.h" -o /dev/null --max-time 10 "$GW/projects?x=1"
first="$(hdr <"$work/first.h")"
check "a page without a session redirects" 1 "$(grep -c '^http/[0-9.]* 302' <<<"$first")"
login="$(loc <<<"$first")"
contains "the redirect goes to the identity provider" "$ISSUER/auth?" "$login"
contains "it asks for an authorization code" "response_type=code" "$login"
contains "with the gateway's client id" "client_id=$CLIENT_ID" "$login"
contains "with a PKCE challenge" "code_challenge_method=s256" "$login"
contains "with a nonce" "nonce=" "$login"
contains "with the API audience" "audience=$AUDIENCE" "$login"
contains "returning to the gateway's callback" "redirect_uri=https%3a%2f%2flocalhost%3a9443%2fauth%2fcallback" "$login"
back="$(curl -s -D - -o /dev/null --max-time 10 "$(raw_location <"$work/first.h")" | raw_location)"
contains "the identity provider returns a code to the callback" "$GW/auth/callback?code=" "$back"
done_headers="$(curl -sk -c "$jar" -b "$jar" -D "$work/callback.h" -o "$work/callback.body" --max-time 10 "$back"; hdr <"$work/callback.h")"
contains "the callback returns to the page first asked for" "location: /projects?x=1" "$done_headers"
cookie_line="$(grep '^set-cookie: __host-tracersaurus' <<<"$done_headers" | head -1)"
contains "the session cookie is HttpOnly" "httponly" "$cookie_line"
contains "the session cookie is Secure" "secure" "$cookie_line"
contains "the session cookie is SameSite=Lax" "samesite=lax" "$cookie_line"
contains "the session cookie is for the whole site" "path=/" "$cookie_line"
lacks "the session cookie names no domain" "domain=" "$cookie_line"
check "the gateway exchanged the code" 1 "$(stat codes_exchanged)"
check "with the right client secret" 0 "$(stat bad_client)"
check "with the right PKCE verifier" 0 "$(stat bad_pkce)"
first_token="$(idp_stats | python3 -c "import json,sys;print(json.load(sys.stdin)['access_tokens'][-1])")"
lacks "the callback answer holds no token" "$first_token" "$(cat "$work/callback.h" "$work/callback.body")"
lacks "the session cookie is not the token" "$first_token" "$(cat "$jar")"

me_answer="$(curl -sk -b "$jar" --max-time 10 "$api")"
contains "a session reaches the backend" '"stub":"backend"' "$me_answer"
contains "the gateway forwards the session's access token" "Bearer $first_token" "$me_answer"
contains "the session cookie is not forwarded" '"cookie":""' "$me_answer"
page="$(curl -sk -b "$jar" -D - --max-time 10 "$GW/projects" | tr -d '\r')"
contains "a page with a session is the UI" "stub frontend" "$page"
lacks "the UI does not get the token" "$first_token" "$page"

own="$(curl -sk -b "$jar" -H "Authorization: Bearer $good" --max-time 10 "$api")"
contains "a request with its own token keeps it" "Bearer $good" "$own"
lacks "and does not get the session's" "$first_token" "$own"
own_key="$(curl -sk -b "$jar" -H 'X-API-Key: trsk_abc_secret' --max-time 10 "$api")"
contains "a request with an API key keeps it" '"api_key":"trsk_abc_secret"' "$own_key"
contains "and gets no session token" '"authorization":""' "$own_key"
check "/mcp is never a session" 401 "$(status -b "$jar" "$GW/mcp")"

write() { curl -sk -b "$jar" -o "$work/write.body" -w '%{http_code}' --max-time 10 -X POST \
  -H 'Content-Type: application/json' --data '{}' "$@" "$GW/api/v1/projects"; }
check "a write with the CSRF header reaches the backend" 200 "$(write -H 'X-Tracersaurus-CSRF: 1' -H "Origin: $UI_ORIGIN")"
check "a same-origin write without Origin passes" 200 "$(write -H 'X-Tracersaurus-CSRF: 1')"
check "a write without the CSRF header is 403" 403 "$(write -H "Origin: $UI_ORIGIN")"
contains "the refusal is a problem" '"type":"https://tracersaurus.dev/problems/csrf"' "$(cat "$work/write.body")"
lacks "the refusal never reached the backend" '"stub":"backend"' "$(cat "$work/write.body")"
lacks "the refusal carries a trace id" '"traceId":""' "$(cat "$work/write.body")"
check "a write from another site is 403" 403 "$(write -H 'X-Tracersaurus-CSRF: 1' -H 'Origin: https://evil.example')"
check "a write with a wrong CSRF value is 403" 403 "$(write -H 'X-Tracersaurus-CSRF: yes' -H "Origin: $UI_ORIGIN")"
check "a write without a session is 401" 401 "$(curl -sk -o /dev/null -w '%{http_code}' --max-time 10 -X POST -H 'X-Tracersaurus-CSRF: 1' "$GW/api/v1/projects")"

# Renewal: wait until the token is inside the 30-second leeway, then ask ten times at once.
sleep $((ACCESS_TTL - 30 + 2))
renewed="$(seq 1 10 | xargs -P 10 -I{} curl -sk -b "$jar" -o /dev/null -w '%{http_code}\n' --max-time 20 "$api" | sort | uniq -c | tr -s ' ')"
check "parallel requests during renewal all succeed" " 10 200" "$renewed"
refreshes="$(stat refreshes)"
if [ "$refreshes" -ge 1 ]; then ok "the gateway renewed the access token ($refreshes refresh grants)"; else fail "renewal" "no refresh grant"; fi
lacks "the backend gets the renewed token" "Bearer $first_token\"" "$(curl -sk -b "$jar" --max-time 10 "$api")"

# Another gateway with the same session secret accepts the session (REQ-AUTH-027): a new
# instance has none of the old one's memory, so the cookie alone carries the session.
docker restart "$gateway" >/dev/null && wait_gateway
check "a session works on another gateway instance" 200 "$(status -b "$jar" "$api")"

out="$(curl -sk -c "$jar" -b "$jar" -D - -o /dev/null --max-time 10 "$GW/logout" | hdr)"
contains "logout goes to the identity provider's end-session endpoint" "location: $ISSUER/logout" "$out"
contains "and asks it to return to the Signed-out page" "post_logout_redirect_uri=https%3a%2f%2flocalhost%3a9443%2fsigned-out" "$out"
check "after logout the API is 401" 401 "$(status -b "$jar" "$api")"
check "after logout a page redirects to the login" 302 "$(status -b "$jar" "$GW/projects")"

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

# ---- compression (#268): large JSON lists only, so no secret and no ETag
# encoding METHOD PATH -> the answer's Content-Encoding, or "none"
encoding() {
  local got
  got="$(curl -sk -D - -o /dev/null --max-time 10 -X "$1" -H 'Accept-Encoding: gzip' -H "Authorization: Bearer $good" "$GW$2" |
    tr -d '\r' | lower | sed -n 's/^content-encoding: //p')"
  echo "${got:-none}"
}
id=0b6f6a3e-1f6e-4c8b-9a7e-0f4b8c1d2e3f
for path in /api/v1/projects /api/v1/releases "/api/v1/schedule?from=2027-01-01" "/api/v1/trains/$id/members" \
  "/api/v1/projects/$id/staging" "/api/v1/service-versions/$id/dependency-graph"; do
  check "GET $path is compressed" gzip "$(encoding GET "$path")"
done
packed="$(curl -sk --compressed --max-time 10 -H "Authorization: Bearer $good" "$GW/api/v1/projects")"
contains "a compressed answer unpacks to the backend's" '"stub":"backend"' "$packed"
headers="$(curl -sk -D - -o /dev/null --max-time 10 -H 'Accept-Encoding: gzip' -H "Authorization: Bearer $good" "$GW/api/v1/projects" | tr -d '\r' | lower)"
contains "a compressed answer varies by Accept-Encoding" "vary: accept-encoding" "$headers"
lacks "no encoding is forced on a client" "content-encoding" "$(curl -sk -D - -o /dev/null --max-time 10 -H "Authorization: Bearer $good" "$GW/api/v1/projects" | lower)"
# The answers that show a secret once (BREACH).
check "a new API key is not compressed" none "$(encoding POST /api/v1/me/api-keys)"
check "a new webhook secret is not compressed" none "$(encoding POST "/api/v1/projects/$id/webhooks")"
check "/mcp is not compressed" none "$(encoding POST /mcp)"
# Compression would turn a strong ETag into a weak one, which If-Match refuses.
for path in "/api/v1/projects/$id" "/api/v1/projects/$id/sprint-schedule" "/api/v1/services/$id" \
  "/api/v1/services/$id/stage-rules" "/api/v1/service-versions/$id" "/api/v1/packages/$id" \
  "/api/v1/trains/$id" "/api/v1/webhooks/$id"; do
  etag="$(curl -sk -D - -o /dev/null --max-time 10 -H 'Accept-Encoding: gzip' -H "Authorization: Bearer $good" "$GW$path" |
    tr -d '\r' | sed -n 's/^[Ee][Tt]ag: //p')"
  check "GET $path keeps its strong ETag" '"7"' "$etag"
done
written="$(curl -sk --compressed --max-time 10 -X PATCH -H "Authorization: Bearer $good" -H 'Content-Type: application/json' \
  -H 'If-Match: "7"' --data '{}' "$GW/api/v1/projects/$id")"
contains "If-Match reaches the backend unchanged" '"if_match":""7""' "$written"

# ---- metrics and configuration errors
metrics="$(curl -s --max-time 10 http://localhost:9091/apisix/prometheus/metrics | head -c 3000)"
contains "Prometheus metrics are exported on their own port" "apisix_" "$metrics"
check "the gateway has no Admin API" 000 "$(status "http://localhost:9180/apisix/admin/routes")"
log="$(docker logs "$gateway" 2>&1)"
lacks "the gateway log holds no access token" "$first_token" "$log"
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
