#!/usr/bin/env bash
# End-to-end test of the local stack (T1.20): starts it with the example realm
# plus one test client, logs in as the UI does (authorization code with PKCE),
# and checks roles, tenants and the gateway's behavior at https://localhost:9443.
# Needs: docker compose, openssl, jq, curl. Removes the stack and its database after.
#   make stack-test        (KEEP_STACK=1 leaves it running)
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export COMPOSE_PROJECT_NAME="tracersaurus-test-$$"
work="$(mktemp -d)"
ISSUER=http://localhost:8180/realms/tracersaurus
GW=https://localhost:9443
PASSWORD=tracersaurus-example
fails=0

cleanup() {
  [ -n "${KEEP_STACK:-}" ] || "$here/stack.sh" reset >/dev/null 2>&1
  rm -rf "$work"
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

# The example realm plus a client that may use the password grant, for the role matrix.
jq '.clients += [
  {"clientId":"tracersaurus-test","publicClient":true,"directAccessGrantsEnabled":true,"standardFlowEnabled":false,
   "defaultClientScopes":["tracersaurus"],"optionalClientScopes":[]},
  {"clientId":"tracersaurus-test-noscope","publicClient":true,"directAccessGrantsEnabled":true,"standardFlowEnabled":false,
   "defaultClientScopes":[],"optionalClientScopes":[]}
]' "$here/../keycloak/realm-tracersaurus.json" >"$work/realm.json"
export REALM_FILE="$work/realm.json"

"$here/stack.sh" up >"$work/up.log" 2>&1 || { echo "the stack did not start"; docker compose version; tail -60 "$work/up.log"; exit 2; }
for _ in $(seq 1 90); do
  [ "$(status "$ISSUER/.well-known/openid-configuration")" = 200 ] && [ "$(status "$GW/api/v1/me")" = 401 ] && break
  sleep 2
done
[ "$(status "$GW/api/v1/me")" = 401 ] || { echo "the gateway does not answer"; docker compose -f "$here/compose.yaml" logs --tail 30 >&2; exit 2; }

# ---- the browser login at the gateway (ADR 0020): Keycloak's form, the code
# exchange by the gateway, the session's token at the backend.
# shellcheck source=deploy/keycloak/test/gateway-login.sh
. "$here/../keycloak/test/gateway-login.sh"
jar="$work/jar-user"
if gateway_login "$GW" acme-user "$PASSWORD" "$jar"; then ok "a browser signs in through the gateway (code flow, confidential client)"; else fail "a browser signs in through the gateway"; fi
check "the session's token works at the backend: acme user" 'acme user' "$(curl -sk -b "$jar" "$GW/api/v1/me" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "the UI asks for a login without a session" 302 "$(status "$GW/")"
check "the UI is served with a session" 200 "$(status -b "$jar" "$GW/")"
check "the Signed-out page needs no session" 200 "$(status "$GW/signed-out")"
check "the UI's runtime configuration names no identity provider" 0 "$(curl -sk "$GW/config.json" | grep -c 'realms')"
"$here/../check-ui-headers.sh" "$GW/signed-out" >"$work/headers.out" && ok "the UI's security headers (CSP, nosniff, referrer policy, HSTS, no framing)" || fail "the UI's security headers" "$(grep FAIL "$work/headers.out")"
check "/healthz is not reachable through the gateway" 404 "$(status "$GW/healthz")"
check "/metrics is not reachable through the gateway" 404 "$(status "$GW/metrics")"

# ---- the role test through the gateway (the backend decides)
token() { curl -s --max-time 20 -d grant_type=password -d "client_id=${2:-tracersaurus-test}" -d "username=$1" -d "password=$PASSWORD" \
  "$ISSUER/protocol/openid-connect/token" | jq -r '.access_token // empty'; }
me() { curl -sk --max-time 10 -H "Authorization: Bearer $1" "${@:2}" "$GW/api/v1/me"; }
check "acme-viewer is a viewer of acme" 'acme viewer' "$(me "$(token acme-viewer)" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "both roles: user wins" 'acme user' "$(me "$(token acme-both)" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "a user without a role is 403" 403 "$(status -H "Authorization: Bearer $(token acme-norole)" "$GW/api/v1/me")"
check "a valid token of a tenant that does not exist is 403" 403 "$(status -H "Authorization: Bearer $(token globex-user)" "$GW/api/v1/me")"
no_scope="$(status -H "Authorization: Bearer $(token acme-user tracersaurus-test-noscope)" "$GW/api/v1/me")"
case "$no_scope" in 401 | 403) ok "a token without the audience is rejected ($no_scope)" ;; *) fail "a token without the audience is rejected" "got $no_scope" ;; esac
check "no token is 401" 401 "$(status "$GW/api/v1/me")"
check "a forged tenant header changes nothing" 'acme' "$(me "$(token acme-user)" -H 'X-Tenant: globex' -H 'X-Forwarded-User: root' | jq -r .tenant.name)"

# ---- compression at the gateway (#268), with the real backend
bearer="Authorization: Bearer $(token acme-user)"
pad="$(printf 'x%.0s' $(seq 1 1500))"
project="$(curl -sk --max-time 10 -H "$bearer" -H 'Content-Type: application/json' \
  --data "{\"name\":\"gzip-check\",\"description\":\"$pad\"}" "$GW/api/v1/projects" | jq -r .id)"
# head_of CURL_ARGS... -> the answer's headers for a client that accepts gzip
head_of() { curl -sk -D - -o "$work/body" --max-time 10 -H "$bearer" -H 'Accept-Encoding: gzip' "$@" | tr -d '\r'; }
header() { sed -n "s/^$1: //Ip"; }
listed="$(head_of "$GW/api/v1/projects")"
check "a large list is compressed" gzip "$(header content-encoding <<<"$listed")"
check "and unpacks to the list" gzip-check "$(gzip -dc "$work/body" | jq -r '.items[] | select(.name == "gzip-check") | .name')"
expires="$(date -u -d '+1 day' +%Y-%m-%dT%H:%M:%SZ)"
created="$(head_of -H 'Content-Type: application/json' --data "{\"name\":\"gzip-check\",\"expiresAt\":\"$expires\"}" "$GW/api/v1/me/api-keys")"
check "a new API key is not compressed" "" "$(header content-encoding <<<"$created")"
contains_secret="$(jq -r '.secret | startswith("trsk_")' "$work/body")"
check "and was created" true "$contains_secret"
read_one="$(head_of "$GW/api/v1/projects/$project")"
check "a single resource is not compressed" "" "$(header content-encoding <<<"$read_one")"
etag="$(header etag <<<"$read_one")"
check "a read followed by a write with If-Match works" 200 \
  "$(status -X PATCH -H "$bearer" -H 'Accept-Encoding: gzip' -H 'Content-Type: application/json' -H "If-Match: $etag" \
    --data '{"description":"changed"}' "$GW/api/v1/projects/$project")"

echo
if [ "$fails" -ne 0 ]; then
  echo "$fails check(s) failed"
  docker compose -f "$here/compose.yaml" logs --tail 15 backend gateway 2>&1 | cut -c1-300
  exit 1
fi
echo "all stack checks passed"
