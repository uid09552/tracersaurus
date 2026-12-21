#!/bin/sh
# Container start (T1.17): validate the environment, write /tmp/runtime/config.json,
# then run nginx in the foreground.
#
#   TRACERSAURUS_API_BASE_PATH   optional, default /api, a path on this origin
#
# The gateway runs the OIDC login (ADR 0020), so the UI needs no OIDC settings.
# Values are checked against strict patterns instead of escaped: nothing that
# could break out of JSON is accepted.
set -eu

fail() {
  echo "tracersaurus-ui: $*" >&2
  exit 1
}

# check <name> <value> <extended regex>
check() {
  if [ "$(printf '%s' "$2" | wc -l)" -ne 0 ] || ! printf '%s' "$2" | grep -Eq "$3"; then
    fail "$1 is invalid"
  fi
}

for old in TRACERSAURUS_OIDC_AUTHORITY TRACERSAURUS_OIDC_CLIENT_ID TRACERSAURUS_OIDC_AUDIENCE; do
  eval "set_value=\${$old:-}"
  [ -z "$set_value" ] || echo "tracersaurus-ui: $old is ignored: the gateway runs the login (ADR 0020)" >&2
done

api_base="${TRACERSAURUS_API_BASE_PATH:-/api}"
path='(/[A-Za-z0-9._~-]+)*/?'
check TRACERSAURUS_API_BASE_PATH "$api_base" "^${path}\$"
case "$api_base" in /*) ;; *) fail "TRACERSAURUS_API_BASE_PATH is invalid" ;; esac

mkdir -p /tmp/runtime
printf '{"apiBasePath":"%s"}' "$api_base" >/tmp/runtime/config.json

echo "tracersaurus-ui: API base path $api_base" >&2
exec nginx -g 'daemon off;'
