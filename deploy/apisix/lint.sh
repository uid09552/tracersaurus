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

[ "$bad" -eq 0 ] && echo "ok: gateway configuration"
exit "$bad"
