# Database

The service stores everything in PostgreSQL (16 or newer), through Diesel and `diesel-async` with a bounded `bb8` pool.

## Configuration

| Key | Default | Meaning |
| --- | --- | --- |
| `database_url` | none | `postgres://user:password@host:5432/dbname`. A secret: no flag, never logged. |
| `db_pool_size` | 10 | Maximum connections per process (1 to 100). |
| `db_connect_timeout_secs` | 5 | How long to wait to open or acquire a connection (1 to 60). |

The service starts without a database. `/readyz` then answers 503 until the database is reachable and migrated; `/healthz` (liveness) never depends on it.

## Migrations

Versioned SQL lives in `backend/migrations/<timestamp>_<name>/{up,down}.sql` and is compiled into the binary. Never edit an applied migration; add a new one (expand and contract).

```sh
tracersaurus migrate          # applies pending migrations, then exits
```

* Runs as a separate step (the Helm pre-upgrade Job), never at service startup.
* An advisory lock serializes concurrent runs: two Jobs never apply the same migration twice.
* Idempotent: a second run prints `database is up to date`.
* The first migration creates the `pg_trgm` extension. Managed PostgreSQL services allow it, but the migrating role may need permission: on RDS and Cloud SQL the role must be a member of the admin role, on Azure the extension must be allow-listed.

## Readiness

`GET /readyz` answers 200 when a connection can be acquired and every embedded migration is recorded in `__diesel_schema_migrations`, otherwise 503 with no body. Failures are never described to the client.

## Tests

Database tests run against a real PostgreSQL and create one disposable database per test. `make test` (and `make verify`) wrap them in `backend/scripts/with-postgres.sh`:

* With `TRACERSAURUS_TEST_DATABASE_URL` set (a CI service, a local server, a container), the tests use that server. The role needs `CREATEDB`.
* Without it, the script starts a throwaway cluster from the PostgreSQL binaries on `PATH` or in `/usr/lib/postgresql/*/bin`, and removes it afterwards. The GitHub-hosted `ubuntu-latest` runner has them.

The database tests are never skipped: a missing server fails them with a message.
