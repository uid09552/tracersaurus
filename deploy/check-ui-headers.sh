#!/usr/bin/env bash
# Asserts the security headers of the UI as the gateway delivers it (T1.14,
# docs/guardrails/security.md A02). Used by the stack test and the cluster test.
#   deploy/check-ui-headers.sh URL           fetch URL (self-signed certificates accepted) and check
#                                            (CHECK_RESOLVE=host:port:ip connects to that address, for a gateway that answers by name only)
#   deploy/check-ui-headers.sh --file FILE   check saved response headers (for the self-test)
# Prints one line per check and exits 1 if any fails.
set -uo pipefail
if [ "${1:-}" = "--file" ]; then
  headers="$(tr -d '\r' <"${2:?file}")"
else
  resolve=()
  [ -z "${CHECK_RESOLVE:-}" ] || resolve=(--resolve "$CHECK_RESOLVE")
  headers="$(curl -sk "${resolve[@]}" --max-time 10 -D - -o /dev/null "${1:?url}" | tr -d '\r')"
fi
fails=0
ok() { echo "ok   $1"; }
fail() { echo "FAIL $1"; fails=$((fails + 1)); }
header() { grep -i "^$1:" <<<"$headers" | head -1 | cut -d: -f2- | sed 's/^ *//'; }
has() { # has NAME HEADER NEEDLE
  if grep -qF -- "$3" <<<"$(header "$2")"; then ok "$1"; else fail "$1 ($2 lacks: $3)"; fi
}

csp="$(header Content-Security-Policy)"
[ -n "$csp" ] || fail "a Content-Security-Policy is sent"
has "CSP: default-src is self" Content-Security-Policy "default-src 'self'"
has "CSP: scripts only from self" Content-Security-Policy "script-src 'self';"
has "CSP: fonts only from self (self-hosted fonts)" Content-Security-Policy "font-src 'self';"
has "CSP: no plugins" Content-Security-Policy "object-src 'none'"
has "CSP: no framing" Content-Security-Policy "frame-ancestors 'none'"
if grep -qE "script-src[^;]*'unsafe-(inline|eval)'" <<<"$csp"; then fail "CSP: scripts allow unsafe-inline or unsafe-eval"; else ok "CSP: scripts do not allow unsafe-inline or unsafe-eval"; fi
# Outside connect-src (the OIDC authority) no directive may name another origin or a wildcard.
others="$(tr ';' '\n' <<<"$csp" | grep -v '^ *connect-src' | grep -E 'https?:|\*' || true)"
if [ -z "$others" ]; then ok "CSP: no external origin or wildcard outside connect-src"; else fail "CSP: external origin or wildcard outside connect-src: $others"; fi
has "X-Content-Type-Options is nosniff" X-Content-Type-Options nosniff
has "Referrer-Policy is no-referrer" Referrer-Policy no-referrer
has "Cross-Origin-Opener-Policy is same-origin" Cross-Origin-Opener-Policy same-origin
has "Cross-Origin-Embedder-Policy is require-corp" Cross-Origin-Embedder-Policy require-corp
has "Cross-Origin-Resource-Policy is same-origin" Cross-Origin-Resource-Policy same-origin
has "HSTS is set" Strict-Transport-Security "max-age="
has "X-Frame-Options is DENY" X-Frame-Options DENY
[ "$fails" -eq 0 ]
