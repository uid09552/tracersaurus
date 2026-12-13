#!/usr/bin/env bash
# Runs a command with TRACERSAURUS_TEST_DATABASE_URL pointing at a Postgres
# server that tests may create disposable databases on (ADR 0014, C1).
#
# Usage: with-postgres.sh COMMAND [ARGS...]
#   - If TRACERSAURUS_TEST_DATABASE_URL is already set (a CI service, a local
#     server, a container), the command runs against it unchanged.
#   - Otherwise a throwaway cluster is started from the Postgres binaries found
#     on PATH or in /usr/lib/postgresql/*/bin, bound to 127.0.0.1 on a free
#     port with trust authentication, and removed afterwards. As root the
#     cluster runs as the `postgres` user, because Postgres refuses root.
set -euo pipefail

if [ $# -eq 0 ]; then
  echo "usage: $0 COMMAND [ARGS...]" >&2
  exit 2
fi

if [ -n "${TRACERSAURUS_TEST_DATABASE_URL:-}" ]; then
  exec "$@"
fi

bindir=""
if command -v initdb >/dev/null 2>&1; then
  bindir="$(dirname "$(command -v initdb)")"
else
  for candidate in /usr/lib/postgresql/*/bin; do
    [ -x "$candidate/initdb" ] && bindir="$candidate"
  done
fi
if [ -z "$bindir" ]; then
  echo "error: no Postgres server found. Install PostgreSQL (initdb, pg_ctl) or set" >&2
  echo "TRACERSAURUS_TEST_DATABASE_URL to the URL of a server tests may create databases on," >&2
  echo "for example postgres://postgres:postgres@127.0.0.1:5432/postgres" >&2
  exit 1
fi

root="$(mktemp -d)"
as_user=()
if [ "$(id -u)" = 0 ]; then
  chown postgres "$root"
  as_user=(runuser -u postgres --)
fi
data="$root/data"
port="$(python3 -c 'import socket; s = socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')"

cleanup() {
  "${as_user[@]}" "$bindir/pg_ctl" -D "$data" -m immediate stop >/dev/null 2>&1 || true
  rm -rf "$root"
}
trap cleanup EXIT

"${as_user[@]}" "$bindir/initdb" -D "$data" -U postgres --auth=trust --no-sync >/dev/null
"${as_user[@]}" "$bindir/pg_ctl" -D "$data" -w -l "$root/postgres.log" \
  -o "-p $port -c listen_addresses=127.0.0.1 -c unix_socket_directories=$root -c fsync=off" start >/dev/null

export TRACERSAURUS_TEST_DATABASE_URL="postgres://postgres@127.0.0.1:$port/postgres"
"$@"
