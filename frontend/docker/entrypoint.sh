#!/bin/sh
# Container start (T1.17): validate the environment, write /tmp/runtime/config.json
# and the CSP connect-src origin, then run nginx in the foreground.
#
#   TRACERSAURUS_OIDC_AUTHORITY  required, https:// (http:// only for localhost)
#   TRACERSAURUS_OIDC_CLIENT_ID  required
#   TRACERSAURUS_OIDC_AUDIENCE   optional
#   TRACERSAURUS_API_BASE_PATH   optional, default /api, a path on this origin
#
# Values are checked against strict patterns instead of escaped: nothing that
# could break out of JSON or the nginx configuration is accepted.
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

authority="${TRACERSAURUS_OIDC_AUTHORITY:-}"
client_id="${TRACERSAURUS_OIDC_CLIENT_ID:-}"
audience="${TRACERSAURUS_OIDC_AUDIENCE:-}"
api_base="${TRACERSAURUS_API_BASE_PATH:-/api}"

[ -n "$authority" ] || fail "TRACERSAURUS_OIDC_AUTHORITY is required"
[ -n "$client_id" ] || fail "TRACERSAURUS_OIDC_CLIENT_ID is required"

path='(/[A-Za-z0-9._~-]+)*/?'
check TRACERSAURUS_OIDC_AUTHORITY "$authority" \
  "^(https://[A-Za-z0-9.-]+|http://(localhost|127\.0\.0\.1))(:[0-9]{1,5})?${path}\$"
check TRACERSAURUS_OIDC_CLIENT_ID "$client_id" '^[A-Za-z0-9._:-]{1,200}$'
[ -z "$audience" ] || check TRACERSAURUS_OIDC_AUDIENCE "$audience" '^[A-Za-z0-9._:/-]{1,200}$'
check TRACERSAURUS_API_BASE_PATH "$api_base" "^${path}\$"
case "$api_base" in /*) ;; *) fail "TRACERSAURUS_API_BASE_PATH is invalid" ;; esac

origin="$(printf '%s' "$authority" | sed -E 's#^(https?://[^/]+).*#\1#')"

mkdir -p /tmp/runtime
printf '{"oidcAuthority":"%s","oidcClientId":"%s","oidcAudience":"%s","apiBasePath":"%s"}' \
  "$authority" "$client_id" "$audience" "$api_base" >/tmp/runtime/config.json
printf 'set $oidc_origin "%s";\n' "$origin" >/tmp/runtime/oidc-origin.conf

echo "tracersaurus-ui: OIDC authority $authority, API base path $api_base" >&2
exec nginx -g 'daemon off;'
