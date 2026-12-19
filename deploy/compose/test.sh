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

# ---- the login the UI does: authorization code with PKCE
verifier="$(openssl rand -base64 48 | tr -d '=+/\n' | cut -c1-64)"
challenge="$(printf %s "$verifier" | openssl dgst -sha256 -binary | openssl base64 -A | tr '+/' '-_' | tr -d '=')"
redirect="$GW/"
login() { # login USER -> access token
  local jar="$work/jar-$1" page action location code
  page="$(curl -s -c "$jar" --max-time 20 -G "$ISSUER/protocol/openid-connect/auth" \
    --data-urlencode client_id=tracersaurus-ui --data-urlencode "redirect_uri=$redirect" --data-urlencode response_type=code \
    --data-urlencode scope=openid --data-urlencode "code_challenge=$challenge" --data-urlencode code_challenge_method=S256)"
  action="$(sed -n 's/.*action="\([^"]*\)".*/\1/p' <<<"$page" | head -1 | sed 's/&amp;/\&/g')"
  [ -n "$action" ] || return 1
  location="$(curl -s -b "$jar" -c "$jar" --max-time 20 -o /dev/null -D - --data-urlencode "username=$1" --data-urlencode "password=$PASSWORD" "$action" |
    tr -d '\r' | sed -n 's/^[Ll]ocation: //p')"
  code="$(sed -n 's/.*[?&]code=\([^&]*\).*/\1/p' <<<"$location")"
  [ -n "$code" ] || return 1
  curl -s --max-time 20 -d grant_type=authorization_code -d client_id=tracersaurus-ui --data-urlencode "redirect_uri=$redirect" \
    -d "code=$code" -d "code_verifier=$verifier" "$ISSUER/protocol/openid-connect/token" | jq -r '.access_token // empty'
}
t="$(login acme-user)"
[ -n "$t" ] && ok "login with the UI client (code flow, PKCE) gives an access token" || fail "login with the UI client gives an access token"
check "the login's token works at the gateway: acme user" 'acme user' "$(curl -sk -H "Authorization: Bearer $t" "$GW/api/v1/me" | jq -r '[.tenant.name, .roles[0]] | join(" ")')"
check "the UI is served at the gateway" 200 "$(status "$GW/")"
check "the UI's runtime configuration names the issuer" true "$(curl -sk "$GW/config.json" | grep -c 'localhost:8180/realms/tracersaurus' | jq '. > 0')"
"$here/../check-ui-headers.sh" "$GW/" >"$work/headers.out" && ok "the UI's security headers (CSP, nosniff, referrer policy, HSTS, no framing)" || fail "the UI's security headers" "$(grep FAIL "$work/headers.out")"
check "plain http redirects" 301 "$(status http://localhost:9080/)"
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
check "a forged tenant header changes nothing" 'acme' "$(me "$t" -H 'X-Tenant: globex' -H 'X-Forwarded-User: root' | jq -r .tenant.name)"

echo
if [ "$fails" -ne 0 ]; then
  echo "$fails check(s) failed"
  docker compose -f "$here/compose.yaml" logs --tail 15 backend gateway 2>&1 | cut -c1-300
  exit 1
fi
echo "all stack checks passed"
