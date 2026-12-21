#!/usr/bin/env bash
# Tests for lint.sh (task T1.18): the real configuration passes, and each rule
# fails on a copy that breaks it. Run by `make verify-ci`.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
fails=0

expect() { # expect NAME WANT_EXIT
  "$here/lint.sh" "$tmp/d" >"$tmp/out" 2>&1
  local got=$?
  if [ "$got" -eq "$2" ]; then echo "ok   $1"; else echo "FAIL $1 (exit $got, want $2)"; sed 's/^/     /' "$tmp/out"; fails=$((fails + 1)); fi
}
fresh() { rm -rf "$tmp/d"; mkdir "$tmp/d"; cp "$here/apisix.yaml" "$here/config.yaml" "$tmp/d/"; }
mutate() { # mutate NAME FILE SED_EXPRESSION
  fresh
  sed -i "$3" "$tmp/d/$2"
  expect "$1" 1
}

fresh; expect "the real configuration passes" 0
mutate "a missing #END" apisix.yaml '$d'
mutate "a literal client secret" apisix.yaml 's|client_secret: .*|client_secret: hunter2|'
mutate "a literal TLS key" apisix.yaml 's|key: "\$ENV://TLS_KEY"|key: "-----BEGIN PRIVATE KEY-----"|'
mutate "wildcard CORS" apisix.yaml 's|allow_origins: .*|allow_origins: "*"|'
mutate "no TLS verification of the identity provider" apisix.yaml 's|ssl_verify: true|ssl_verify: false|'
mutate "not bearer only" apisix.yaml 's|bearer_only: true|bearer_only: false|'
mutate "unauthenticated requests pass" apisix.yaml 's|unauth_action: deny|unauth_action: pass|'
mutate "no https redirect" apisix.yaml 's|http_to_https: true|http_to_https: false|'
mutate "identity headers not removed" apisix.yaml '/X-Tenant$/d; /X-Tenant-Id$/d; /X-Tenant-Name$/d'
mutate "an insecure session cookie" apisix.yaml 's|cookie_secure: true|cookie_secure: false|'
mutate "a session cookie readable by scripts" apisix.yaml 's|cookie_http_only: true|cookie_http_only: false|'
mutate "a session cookie without SameSite" apisix.yaml 's|cookie_same_site: Lax|cookie_same_site: None|'
mutate "a session cookie without the __Host- prefix" apisix.yaml 's|cookie_name: __Host-tracersaurus|cookie_name: tracersaurus|'
mutate "a login without PKCE" apisix.yaml 's|use_pkce: true|use_pkce: false|'
mutate "unsupported ID token algorithms accepted" apisix.yaml 's|accept_unsupported_alg: false|accept_unsupported_alg: true|'
mutate "no CSRF check on session writes" apisix.yaml 's|\["http_x_tracersaurus_csrf", "==", "1"\], ||'
mutate "the session cookie forwarded to the backend" apisix.yaml '/^ *- Cookie$/d'
mutate "the ID token forwarded" apisix.yaml '0,/set_id_token_header: false/s//set_id_token_header: true/'
mutate "a literal session secret" apisix.yaml 's|secret: "\${{OIDC_SESSION_SECRET}}"|secret: "placeholder-placeholder"|'
mutate "a configured admin API" config.yaml '$a\  admin_key: [{name: admin, key: abc, role: admin}]'

exit "$fails"
