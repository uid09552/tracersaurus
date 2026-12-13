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
mutate "a configured admin API" config.yaml '$a\  admin_key: [{name: admin, key: abc, role: admin}]'

exit "$fails"
