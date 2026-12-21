#!/usr/bin/env bash
# Static checks of the gateway configuration (task T1.18). No docker needed;
# deploy/apisix/test/run.sh loads the files into APISIX, which checks every
# plugin against its schema.
# Usage: lint.sh [DIR]   (default: this directory)
set -uo pipefail
dir="${1:-$(cd "$(dirname "$0")" && pwd)}"
routes="$dir/apisix.yaml"
config="$dir/config.yaml"
bad=0
fail() { echo "error: $1" >&2; bad=1; }

[ -f "$routes" ] && [ -f "$config" ] || { echo "error: apisix.yaml and config.yaml are required" >&2; exit 1; }

# APISIX ignores a routes file that does not end with #END.
[ "$(tail -n 1 "$routes")" = "#END" ] || fail "apisix.yaml must end with #END"

# No secrets in files: secret-looking keys hold an environment reference.
if grep -nE '^\s*(client_secret|key|secret|password|admin_key|api_key|private_key):\s*' "$routes" "$config" |
  grep -vE ':\s*"?(\$ENV://|\$\{\{)|key:\s*(http_x_api_key|remote_addr)$|key_type|^\S+:\s*[0-9]+:\s*#' >/tmp/lint-secrets.$$; then
  while read -r line; do fail "possible secret in a file (use \$ENV:// or \${{VAR}}): $line"; done </tmp/lint-secrets.$$
fi
rm -f /tmp/lint-secrets.$$

# The Admin API stays off and the gateway keeps its own role: standalone data plane.
grep -qE '^\s*role:\s*data_plane' "$config" || fail "config.yaml must set deployment.role: data_plane"
grep -qE '^\s*config_provider:\s*yaml' "$config" || fail "config.yaml must set config_provider: yaml"
grep -qE '^\s*admin_key|^\s*admin:\s*$|allow_admin' "$config" && fail "the Admin API must not be configured"

# Never trust the client: no wildcard CORS, and TLS verification of the identity provider stays on.
grep -nE 'allow_origins:\s*"?\*' "$routes" && fail "CORS must name the UI origin, not *"
grep -nE 'ssl_verify:\s*false' "$routes" "$config" && fail "ssl_verify must not be false"
grep -qE 'bearer_only:\s*true' "$routes" || fail "openid-connect must run in bearer_only mode"
grep -qE 'unauth_action:\s*deny' "$routes" || fail "openid-connect must use unauth_action: deny"
grep -qE 'http_to_https:\s*true' "$routes" || fail "http must be redirected to https"
grep -qE 'X-Forwarded-User' "$routes" && grep -qE 'X-Tenant' "$routes" || fail "incoming identity headers must be removed (X-Tenant, X-Forwarded-User)"

# The browser login (ADR 0020): a hardened session cookie, PKCE, signed ID tokens,
# and a CSRF check on session writes.
grep -qE 'cookie_secure:\s*true' "$routes" || fail "the session cookie must be Secure (cookie_secure: true)"
grep -qE 'cookie_http_only:\s*true' "$routes" || fail "the session cookie must be HttpOnly"
grep -qE 'cookie_same_site:\s*(Lax|Strict)' "$routes" || fail "the session cookie must be SameSite=Lax or Strict"
grep -qE 'cookie_name:\s*__Host-' "$routes" || fail "the session cookie name must start with __Host-"
grep -qE 'use_pkce:\s*true' "$routes" || fail "the browser login must use PKCE"
grep -nE 'accept_unsupported_alg:\s*true|accept_none_alg:\s*true' "$routes" && fail "unsigned or unsupported ID token algorithms must not be accepted"
grep -qE 'accept_unsupported_alg:\s*false' "$routes" || fail "accept_unsupported_alg must be false (the plugin default is true)"
grep -qE 'http_x_tracersaurus_csrf' "$routes" || fail "session writes must require the CSRF header"
grep -qE '^\s*- Cookie$' "$routes" || fail "the session cookie must not be forwarded to the backend"
grep -nE 'set_(id_token|userinfo|refresh_token)_header:\s*true' "$routes" && fail "the gateway must not forward ID token, userinfo or refresh token headers"

[ "$bad" -eq 0 ] && echo "ok: gateway configuration"
exit "$bad"
