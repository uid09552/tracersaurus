#!/usr/bin/env bash
# Image test for frontend/Dockerfile (T1.17). Usage: test-image.sh <image>
#
# Checks: non-root user; starts on a read-only root filesystem with all
# capabilities dropped; /config.json comes from the environment only and is
# not cached; refuses to start on missing or unsafe settings; SPA fallback;
# cache headers; security headers.
set -euo pipefail

image="${1:?usage: test-image.sh <image>}"
failed=0
fail() { echo "FAIL: $*"; failed=1; }
pass() { echo "ok:   $*"; }
containers=()
cleanup() { for c in "${containers[@]}"; do docker rm -f "$c" >/dev/null 2>&1 || true; done; }
trap cleanup EXIT

docker image inspect "$image" >/dev/null 2>&1 || { echo "FAIL: image $image not found"; exit 1; }

user="$(docker image inspect -f '{{.Config.User}}' "$image")"
case "$user" in
  "" | root | 0 | 0:*) fail "image runs as root (User='$user')" ;;
  *) pass "runs as non-root user $user" ;;
esac

# start <name> [env...]: run hardened, print the mapped port once / answers.
start() {
  local name="$1"; shift
  local args=()
  for e in "$@"; do args+=(-e "$e"); done
  docker run -d --name "$name" --read-only --tmpfs /tmp --cap-drop ALL \
    --security-opt no-new-privileges -p 127.0.0.1::8080 "${args[@]}" "$image" >/dev/null
  containers+=("$name")
  local port
  port="$(docker port "$name" 8080/tcp | head -n1 | sed 's/.*://')"
  for _ in $(seq 1 30); do
    if curl -fsS "http://127.0.0.1:${port}/" >/dev/null 2>&1; then echo "$port"; return 0; fi
    sleep 0.3
  done
  docker logs "$name" >&2 || true
  return 1
}

# refuses <description> <variable> [env...]: the container must exit non-zero
# and name the offending variable. The timeout catches a value that slips
# through validation (nginx would then run forever).
refuses() {
  local what="$1" variable="$2"; shift 2
  local args=() output
  for e in "$@"; do args+=(-e "$e"); done
  if output="$(timeout 20 docker run --rm --read-only --tmpfs /tmp "${args[@]}" "$image" 2>&1)"; then
    fail "starts with $what"
  elif grep -q "^tracersaurus-ui: $variable is" <<<"$output"; then
    pass "refuses to start with $what"
  else
    fail "with $what, exits without naming $variable: $output"
  fi
}

port_a="$(start "tracersaurus-ui-test-a-$$")" || { echo "FAIL: container a did not start"; exit 1; }
pass "starts on a read-only root filesystem with all capabilities dropped"
base="http://127.0.0.1:${port_a}"

config="$(curl -fsS "$base/config.json")"
expected_a='{"apiBasePath":"/api"}'
if [ "$config" = "$expected_a" ]; then pass "/config.json reflects the environment"; else fail "/config.json is $config"; fi

# Same image, other environment, other configuration. The OIDC settings of
# earlier versions are ignored: the gateway runs the login (ADR 0020).
port_b="$(start "tracersaurus-ui-test-b-$$" \
  TRACERSAURUS_OIDC_AUTHORITY=https://idp.example.test TRACERSAURUS_API_BASE_PATH=/tracersaurus/api)" ||
  { echo "FAIL: container b did not start"; exit 1; }
config_b="$(curl -fsS "http://127.0.0.1:${port_b}/config.json")"
expected_b='{"apiBasePath":"/tracersaurus/api"}'
if [ "$config_b" = "$expected_b" ]; then pass "a second container with other settings serves other settings"; else fail "/config.json (b) is $config_b"; fi

refuses "an API base path on another origin" TRACERSAURUS_API_BASE_PATH TRACERSAURUS_API_BASE_PATH=//evil.test/api
refuses "a quote in the API base path" TRACERSAURUS_API_BASE_PATH 'TRACERSAURUS_API_BASE_PATH=/a"b'
refuses "a newline in the API base path" TRACERSAURUS_API_BASE_PATH "TRACERSAURUS_API_BASE_PATH=/api
evil"

headers() { curl -fsS -o /dev/null -D - "$base$1" | tr -d '\r'; }
has() { # has <path> <header line regex> <description>
  # Read all headers first: `grep -q` quits at the first match and would break the pipe under pipefail.
  local found
  found="$(headers "$1")"
  if grep -Eiq "$2" <<<"$found"; then pass "$3"; else fail "$3 ($1)"; fi
}

has /config.json '^cache-control: no-store' "/config.json is not cached"
has / '^cache-control: no-cache' "index.html is revalidated"
has /projects/42/services '^content-type: text/html' "deep links fall back to index.html"
main_js="$(curl -fsS "$base/" | grep -Eo 'main-[A-Z0-9]{8}\.js' | head -n1)"
has "/$main_js" '^cache-control: .*immutable' "hashed assets are cached as immutable"
styles_css="$(curl -fsS "$base/" | grep -Eo 'styles-[A-Z0-9]{8}\.css' | head -n1)"
has "/$styles_css" '^cache-control: .*immutable' "hashed stylesheets are cached as immutable"
status="$(curl -s -o /dev/null -w '%{http_code}' "$base/main-AAAAAAAA.js")"
if [ "$status" = 404 ]; then pass "a missing hashed asset is 404, not index.html"; else fail "missing asset returned $status"; fi
# Every chunk, whatever characters its content hash uses (#256). Listed from the
# image itself, so lazy chunks that index.html does not name are checked too.
assets="$(docker exec "tracersaurus-ui-test-a-$$" sh -c 'cd /usr/share/nginx/html && ls *.js *.css')"
uncached=0
total=0
for asset in $assets; do
  total=$((total + 1))
  # Read all headers first, as in `has`: a pipe into `grep -q` breaks under pipefail.
  found="$(headers "/$asset")"
  if ! grep -Eiq '^cache-control: .*immutable' <<<"$found"; then uncached=$((uncached + 1)); echo "not cached: $asset"; fi
done
if [ "$total" -gt 0 ] && [ "$uncached" -eq 0 ]; then
  pass "all $total scripts and stylesheets are cached as immutable"
else
  fail "$uncached of $total scripts and stylesheets are not cached as immutable"
fi
for missing in chunk-AbCd_f-1.js chunk--Ab1_c-d.js; do
  status="$(curl -s -o /dev/null -w '%{http_code}' "$base/$missing")"
  if [ "$status" = 404 ]; then pass "the missing chunk $missing is 404"; else fail "missing chunk $missing returned $status"; fi
done

has / "^content-security-policy: .*default-src 'self'" "CSP default-src 'self'"
has / "^content-security-policy: .*script-src 'self';" "CSP allows only same-origin scripts"
has / "^content-security-policy: .*connect-src 'self';" "CSP connect-src allows the own origin only (the gateway runs the login)"
has / "^content-security-policy: .*frame-ancestors 'none'" "CSP forbids framing"
has / '^x-content-type-options: nosniff' "X-Content-Type-Options"
has / '^referrer-policy: no-referrer' "Referrer-Policy"
has / '^cross-origin-opener-policy: same-origin' "Cross-Origin-Opener-Policy"
has / '^cross-origin-embedder-policy: require-corp' "Cross-Origin-Embedder-Policy"
has / '^cross-origin-resource-policy: same-origin' "Cross-Origin-Resource-Policy"
has / '^strict-transport-security: max-age=' "HSTS"
has "/$main_js" '^x-content-type-options: nosniff' "headers on assets too"
has /config.json "^content-security-policy: " "headers on /config.json too"
if headers / | grep -Eiq '^server: .*[0-9]'; then fail "Server header leaks the version"; else pass "no server version"; fi

[ "$failed" -eq 0 ] && echo "image test: OK" || { echo "image test: FAILED"; exit 1; }
