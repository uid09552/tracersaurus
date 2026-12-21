#!/usr/bin/env bash
# Integration test of the Keycloak example (task T1.19): real Keycloak with the
# example realm, the real backend, and the APISIX gateway from deploy/apisix in
# front of it. Logs in as the example users and checks what the backend and the
# gateway make of the tokens: tenant, role, audience.
#
# Needs: java 21, docker, jq, curl, openssl, a Postgres server (the URL in
# TRACERSAURUS_TEST_DATABASE_URL, as `backend/scripts/with-postgres.sh` sets it)
# and a built backend (BACKEND_BIN, default backend/target/debug/tracersaurus).
#   backend/scripts/with-postgres.sh deploy/keycloak/test/run.sh
# Keycloak comes from its GitHub release, checked against a pinned checksum.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../.." && pwd)"
KC_VERSION=26.4.0
KC_SHA256=9fe5f9213ecf83f24b53b27409f3e0f20e10edce36aaa0828778a57c80f07a87
cache="${XDG_CACHE_HOME:-/tmp}/tracersaurus-keycloak-$KC_VERSION"
BACKEND_BIN="${BACKEND_BIN:-$repo/backend/target/debug/tracersaurus}"
APISIX_IMAGE="${APISIX_IMAGE:-apache/apisix:3.21.0-debian@sha256:1741a8e1186e5c39ea10e6b4fb3e682534d1705efb8328195de5b41ad0657380}"
STUB_IMAGE="${STUB_IMAGE:-$(sed -n 's/^FROM \(nginxinc\/nginx-unprivileged[^ ]*\).*/\1/p' "$repo/frontend/Dockerfile" | head -1)}"
KC_PORT=18090
BACKEND_PORT=18091
ISSUER="http://localhost:$KC_PORT/realms/tracersaurus"
AUDIENCE=tracersaurus
PASSWORD=tracersaurus-example
GW="https://localhost:9443"
work="$(mktemp -d)"
suffix="$$"
containers=()
pids=()
fails=0

cleanup() {
  for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done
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
check() { if [ "$2" = "$3" ]; then ok "$1"; else fail "$1" "want: $2" "got:  $3"; fi; }
status() { curl -sk -o /dev/null -w '%{http_code}' --max-time 10 "$@"; }

[ -n "${TRACERSAURUS_TEST_DATABASE_URL:-}" ] || { echo "set TRACERSAURUS_TEST_DATABASE_URL (see backend/scripts/with-postgres.sh)"; exit 2; }
[ -x "$BACKEND_BIN" ] || { echo "build the backend first: cargo build --manifest-path backend/Cargo.toml (or set BACKEND_BIN)"; exit 2; }

# ---- Keycloak: download once, verify, unpack
if [ ! -x "$cache/keycloak-$KC_VERSION/bin/kc.sh" ]; then
  mkdir -p "$cache"
  curl -fsSL -o "$cache/keycloak.tar.gz" "https://github.com/keycloak/keycloak/releases/download/$KC_VERSION/keycloak-$KC_VERSION.tar.gz" || { echo "cannot download Keycloak"; exit 2; }
  echo "$KC_SHA256  $cache/keycloak.tar.gz" | sha256sum -c --quiet - || { echo "Keycloak checksum mismatch"; rm -f "$cache/keycloak.tar.gz"; exit 2; }
  tar -xzf "$cache/keycloak.tar.gz" -C "$cache"
fi
kc="$cache/keycloak-$KC_VERSION"

# The example realm plus two clients that only the test needs: one that gets
# the tracersaurus scope (audience, tenant, roles), and one that does not.
rm -rf "$work/kc" && cp -R "$kc" "$work/kc"
mkdir -p "$work/kc/data/import"
jq '.clients += [
  {"clientId":"tracersaurus-test","publicClient":true,"directAccessGrantsEnabled":true,"standardFlowEnabled":false,
   "defaultClientScopes":["tracersaurus"],"optionalClientScopes":[]},
  {"clientId":"tracersaurus-test-noscope","publicClient":true,"directAccessGrantsEnabled":true,"standardFlowEnabled":false,
   "defaultClientScopes":[],"optionalClientScopes":[]}
]' "$here/../realm-tracersaurus.json" >"$work/kc/data/import/realm.json"

KC_BOOTSTRAP_ADMIN_USERNAME=admin KC_BOOTSTRAP_ADMIN_PASSWORD="$(openssl rand -hex 12)" \
  "$work/kc/bin/kc.sh" start-dev --http-port="$KC_PORT" --import-realm >"$work/keycloak.log" 2>&1 &
pids+=("$!")

# ---- the backend
db_base="${TRACERSAURUS_TEST_DATABASE_URL%/*}"
db="keycloak_example_$suffix"
db_url="$db_base/$db"
psql_admin() { psql "$TRACERSAURUS_TEST_DATABASE_URL" -v ON_ERROR_STOP=1 -q "$@"; }
psql_admin -c "CREATE DATABASE $db" || { echo "cannot create the database"; exit 2; }
trap 'psql_admin -c "DROP DATABASE IF EXISTS $db WITH (FORCE)" >/dev/null 2>&1; cleanup' EXIT
export TRACERSAURUS_DATABASE_URL="$db_url"
"$BACKEND_BIN" migrate >/dev/null 2>&1 || { echo "migrate failed"; exit 2; }
"$BACKEND_BIN" tenant create acme --display-name "Acme" >/dev/null 2>&1 || { echo "cannot create tenant acme"; exit 2; }
# globex is deliberately not created: a valid token for an unknown tenant must be refused.
TRACERSAURUS_OIDC_ISSUER="$ISSUER" TRACERSAURUS_OIDC_AUDIENCE="$AUDIENCE" \
  "$BACKEND_BIN" serve --bind "127.0.0.1:$BACKEND_PORT" >"$work/backend.log" 2>&1 &
pids+=("$!")

for _ in $(seq 1 120); do
  [ "$(status "$ISSUER/.well-known/openid-configuration")" = 200 ] && break
  sleep 2
done
[ "$(status "$ISSUER/.well-known/openid-configuration")" = 200 ] || { echo "Keycloak did not start"; tail -20 "$work/keycloak.log"; exit 2; }

token() { # token USER [CLIENT]
  curl -s --max-time 20 -d grant_type=password -d "client_id=${2:-tracersaurus-test}" -d "username=$1" -d "password=$PASSWORD" \
    "$ISSUER/protocol/openid-connect/token" | jq -r '.access_token // empty'
}
claims() { jq -R 'split(".")[1] | gsub("-"; "+") | gsub("_"; "/") | @base64d | fromjson' <<<"$1"; }
backend="http://127.0.0.1:$BACKEND_PORT/api/v1/me"

# ---- the claims Keycloak puts in the token
t_user="$(token acme-user)"
[ -n "$t_user" ] && ok "Keycloak issues a token to acme-user" || fail "Keycloak issues a token to acme-user"
c="$(claims "$t_user")"
check "the token names the tenant" acme "$(jq -r .tenant <<<"$c")"
check "the token lists the realm role" '["user"]' "$(jq -c '[.roles[] | select(. == "user" or . == "viewer")]' <<<"$c")"
check "the audience is tracersaurus" true "$(jq '(.aud | if type == "array" then . else [.] end) | index("tracersaurus") != null' <<<"$c")"
check "the issuer is the realm" "$ISSUER" "$(jq -r .iss <<<"$c")"

# ---- the backend decides: tenant and role from the claims
me() { curl -s --max-time 10 -H "Authorization: Bearer $1" "$backend"; }
check "acme-user is a user of acme" 'acme user' "$(me "$t_user" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "acme-viewer is a viewer of acme" 'acme viewer' "$(me "$(token acme-viewer)" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "both roles: user wins" 'acme user' "$(me "$(token acme-both)" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "a user without a role is 403" 403 "$(status -H "Authorization: Bearer $(token acme-norole)" "$backend")"
check "a valid token of a tenant that does not exist is 403" 403 "$(status -H "Authorization: Bearer $(token globex-user)" "$backend")"
check "a token without the tracersaurus scope is 401 (no audience)" 401 "$(status -H "Authorization: Bearer $(token acme-user tracersaurus-test-noscope)" "$backend")"
check "no token is 401" 401 "$(status "$backend")"

# ---- through the gateway
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$work/tls.key" -out "$work/tls.crt" -days 2 \
  -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost" 2>/dev/null
mkdir -p "$work/conf" "$work/logs" "$work/tmp"
chmod 777 "$work/conf" "$work/logs" "$work/tmp"
containers+=("tracersaurus-kc-test-$suffix-stub")
docker run -d --name "tracersaurus-kc-test-$suffix-stub" --network host \
  -v "$repo/deploy/apisix/test/stub-backend.conf:/etc/nginx/nginx.conf:ro" "$STUB_IMAGE" >/dev/null
docker run --rm --user 636:636 --read-only --cap-drop ALL \
  -v "$work/conf:/work/conf" -v "$repo/deploy/apisix:/etc/apisix-config:ro" "$APISIX_IMAGE" \
  sh -c 'cp -R /usr/local/apisix/conf/. /work/conf/ && cp /etc/apisix-config/config.yaml /work/conf/config.yaml && cp /etc/apisix-config/apisix.yaml /work/conf/apisix.yaml' >/dev/null 2>&1 ||
  { echo "cannot prepare the gateway configuration"; exit 2; }
containers+=("tracersaurus-kc-test-$suffix-gateway")
docker run -d --name "tracersaurus-kc-test-$suffix-gateway" --network host \
  --user 636:636 --read-only --cap-drop ALL --security-opt no-new-privileges \
  -v "$work/conf:/usr/local/apisix/conf" -v "$work/logs:/usr/local/apisix/logs" -v "$work/tmp:/tmp" \
  $(for d in client_body proxy fastcgi uwsgi scgi; do printf -- "--tmpfs /usr/local/apisix/%s_temp:uid=636,gid=636,mode=700 " "$d"; done) \
  -e BACKEND_ADDR="127.0.0.1:$BACKEND_PORT" -e FRONTEND_ADDR=127.0.0.1:18082 -e UI_ORIGIN=https://tracersaurus.example.org \
  -e OIDC_ISSUER="$ISSUER" -e OIDC_DISCOVERY_URL="$ISSUER/.well-known/openid-configuration" -e OIDC_AUDIENCE="$AUDIENCE" -e OIDC_CLIENT_SECRET=change-me-gateway-client-secret \
  -e OIDC_CLIENT_ID="$AUDIENCE" -e OIDC_SCOPE="openid profile" -e OIDC_SESSION_SECRET="$(openssl rand -hex 32)" \
  -e OIDC_REDIRECT_URI="$GW/auth/callback" -e OIDC_POST_LOGOUT_REDIRECT_URI="$GW/signed-out" \
  -e TLS_SNI=localhost -e TLS_CERT="$(cat "$work/tls.crt")" -e TLS_KEY="$(cat "$work/tls.key")" \
  "$APISIX_IMAGE" >/dev/null
for _ in $(seq 1 60); do
  [ "$(status "$GW/api/v1/me")" != 000 ] && break
  sleep 1
done
sleep 2

gw="$GW/api/v1/me"
gw_me() { curl -sk --max-time 10 -H "Authorization: Bearer $1" "$gw"; }
check "gateway: acme-user reaches the backend and is a user of acme" 'acme user' "$(gw_me "$t_user" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "gateway: acme-viewer is a viewer" 'acme viewer' "$(gw_me "$(token acme-viewer)" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "gateway: no token is 401" 401 "$(status "$gw")"
no_scope="$(status -H "Authorization: Bearer $(token acme-user tracersaurus-test-noscope)" "$gw")"
case "$no_scope" in 401 | 403) ok "gateway: a token without the audience is rejected ($no_scope)" ;; *) fail "gateway: a token without the audience is rejected" "got $no_scope" ;; esac
check "gateway: a role-less user passes the pre-check and the backend says 403" 403 "$(status -H "Authorization: Bearer $(token acme-norole)" "$gw")"

# ---- browser login at the gateway (ADR 0020): Keycloak's form, the code exchange
# by the gateway, and the session's token at the backend.
# shellcheck source=deploy/keycloak/test/gateway-login.sh
. "$here/gateway-login.sh"
if gateway_login "$GW" acme-user "$PASSWORD" "$work/jar-user"; then ok "gateway: a browser signs in with Keycloak's login form"; else fail "gateway: a browser signs in with Keycloak's login form"; fi
check "gateway: the session's token reaches the backend as acme user" 'acme user' "$(curl -sk -b "$work/jar-user" --max-time 10 "$gw" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
gateway_login "$GW" acme-viewer "$PASSWORD" "$work/jar-viewer"
check "gateway: a viewer's session is a viewer" 'acme viewer' "$(curl -sk -b "$work/jar-viewer" --max-time 10 "$gw" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "gateway: logout ends the session" 401 "$(curl -sk -c "$work/jar-user" -b "$work/jar-user" -o /dev/null --max-time 10 "$GW/logout"; status -b "$work/jar-user" "$gw")"

echo
if [ "$fails" -ne 0 ]; then
  echo "$fails check(s) failed"
  echo "--- backend log"
  grep -v "\"message\":\"request\"" "$work/backend.log" | cut -c1-300 | tail -15
  exit 1
fi
echo "all Keycloak checks passed"
