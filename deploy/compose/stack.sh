#!/usr/bin/env bash
# Helper for `make stack-up`, `stack-down`, `stack-logs` and `docker-build` (T1.20).
#   deploy/compose/stack.sh up|down|logs|build|reset
# `up` makes a self-signed certificate for localhost (kept in deploy/compose/.local,
# which git ignores), builds the images, starts the database, applies the
# migrations, creates the tenants of the example realm, and starts the rest.
# Environment: REALM_FILE (another realm import), KEYCLOAK_ADMIN_PASSWORD,
# SKIP_BUILD=1 (use images that exist already: tracersaurus:local, tracersaurus-ui:local,
# tracersaurus-keycloak:local).
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
local_dir="$here/.local"
compose() { docker compose -f "$here/compose.yaml" "$@"; }
dev_compose() {
  HOST_UID="$(stat -c '%u' "$here/../../frontend")" \
    HOST_GID="$(stat -c '%g' "$here/../../frontend")" \
    docker compose -f "$here/compose.dev.yaml" "$@"
}

certificate() {
  mkdir -p "$local_dir"
  if [ ! -s "$local_dir/tls.crt" ] || [ ! -s "$local_dir/tls.key" ]; then
    openssl req -x509 -newkey rsa:2048 -nodes -keyout "$local_dir/tls.key" -out "$local_dir/tls.crt" -days 30 \
      -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost" 2>/dev/null
    chmod 600 "$local_dir/tls.key"
  fi
  TLS_CERT="$(cat "$local_dir/tls.crt")"
  TLS_KEY="$(cat "$local_dir/tls.key")"
  export TLS_CERT TLS_KEY
}

case "${1:-}" in
  build)
    certificate
    compose build
    ;;
  up)
    certificate
    [ -n "${SKIP_BUILD:-}" ] || compose build
    compose up -d --wait postgres
    compose run -T --rm migrate
    compose up -d
    # The tenants of the example realm (the backend runs in Keycloak's network,
    # so both must be up). A tenant that exists is left as it is; the output is
    # in deploy/compose/.local/tenants.log. globex is not created on purpose:
    # its users show what an unknown tenant gets.
    compose run -T --rm --no-deps backend tenant create acme --display-name Acme >"$local_dir/tenants.log" 2>&1 || true
    echo
    echo "Gateway:  https://localhost:9443  (self-signed certificate; accept it in the browser)"
    echo "Keycloak: http://localhost:8180    admin / ${KEYCLOAK_ADMIN_PASSWORD:-admin-local-only}"
    echo "Users:    acme-user, acme-viewer, globex-user ... with the password tracersaurus-example"
    ;;
  down)
    certificate
    compose down --remove-orphans
    ;;
  reset)
    certificate
    compose down --remove-orphans --volumes
    ;;
  logs)
    certificate
    shift
    compose logs --follow --tail 100 "$@"
    ;;
  up-dev)
    [ -n "${SKIP_BUILD:-}" ] || dev_compose build migrate
    dev_compose up -d --wait postgres
    dev_compose run -T --rm migrate
    dev_compose up -d
    echo
    echo "UI:      http://localhost:4200  (first start installs npm packages; follow with make stack-logs-dev)"
    echo "API:     http://localhost:8080  (dev mode: no login, tenant demo)"
    ;;
  down-dev)
    dev_compose down --remove-orphans
    ;;
  logs-dev)
    shift
    dev_compose logs --follow --tail 100 "$@"
    ;;
  *)
    echo "usage: $0 up|down|reset|logs|build|up-dev|down-dev|logs-dev" >&2
    exit 2
    ;;
esac
