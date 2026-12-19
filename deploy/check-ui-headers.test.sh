#!/usr/bin/env bash
# Self-test of deploy/check-ui-headers.sh: the real headers pass, each broken copy fails.
set -uo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
fails=0
good() {
  printf 'HTTP/2 200\r\n'
  printf '%s\r\n' "content-security-policy: default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src 'self' http://localhost:8180; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'" \
    "x-content-type-options: nosniff" "referrer-policy: no-referrer" "x-frame-options: DENY" "strict-transport-security: max-age=31536000; includeSubDomains" \
    "cross-origin-opener-policy: same-origin" "cross-origin-embedder-policy: require-corp" "cross-origin-resource-policy: same-origin"
}
good >"$work/good"
"$here/check-ui-headers.sh" --file "$work/good" >/dev/null && echo "ok   the real headers pass" || { echo "FAIL the real headers pass"; fails=$((fails + 1)); }
broken() { # broken NAME SED
  sed "$2" "$work/good" >"$work/bad"
  if "$here/check-ui-headers.sh" --file "$work/bad" >/dev/null; then echo "FAIL $1 is caught"; fails=$((fails + 1)); else echo "ok   $1 is caught"; fi
}
broken "no CSP" '/^content-security-policy/d'
broken "an external font origin" "s#font-src 'self'#font-src 'self' https://fonts.example.org#"
broken "unsafe-inline scripts" "s#script-src 'self'#script-src 'self' 'unsafe-inline'#"
broken "a wildcard" "s#img-src 'self' data:#img-src *#"
broken "no frame ban" "s#; frame-ancestors 'none'##"
broken "no nosniff" '/^x-content-type-options/d'
broken "no referrer policy" '/^referrer-policy/d'
broken "no opener policy" '/^cross-origin-opener-policy/d'
broken "no embedder policy" '/^cross-origin-embedder-policy/d'
broken "no resource policy" '/^cross-origin-resource-policy/d'
broken "no HSTS" '/^strict-transport-security/d'
[ "$fails" -eq 0 ]
