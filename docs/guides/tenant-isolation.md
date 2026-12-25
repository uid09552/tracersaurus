# Tenant isolation in the database

Isolation is enforced by PostgreSQL row-level security (ADR 0002), so a query that forgets a `WHERE tenant_id = …` still cannot cross tenants.

## Roles

| Role | Used by | Can |
| --- | --- | --- |
| Owner (any non-superuser that owns the tables; whoever runs `tracersaurus migrate`) | migrations | create and change the schema |
| `tracersaurus_app` (group role, created by the migration) | `serve`, `worker`, `tenant create` | read and write tenant tables through their policies; read and insert `tenants`; nothing else. No `BYPASSRLS`, no superuser, no schema changes |

Run the service with a login role that is a member of `tracersaurus_app` and run `migrate` with the owner:

```sql
CREATE ROLE tracersaurus LOGIN PASSWORD '...' IN ROLE tracersaurus_app;
```

* The migration needs `CREATEROLE` to create `tracersaurus_app` (managed Postgres admin users have it).
* The service's `database_url` must **not** name the owner or a superuser: both can bypass row-level security. Superusers bypass it even with `FORCE`.

## How a request reaches tenant data

`db::with_tenant(&pool, &tenant_id, |conn| ...)` is the only way to get a connection for tenant data. It opens a transaction, sets `app.tenant_id` with `set_config(..., true)` and a bind parameter (so the setting ends with the transaction and a pooled connection never keeps it), and runs the work. Any failure rolls back and returns `DbError::Query`; the cause is logged, never returned. The `TenantId` type only holds a lowercase UUID.

Policies call `current_tenant_id()`, which returns `NULL` when no tenant is set. A comparison with `NULL` matches no row, so a query with no tenant returns zero rows and a write fails its `WITH CHECK`; nothing raises an error that could leak.

## Exceptions

Two tables have a second policy that reads past the tenant. Both name one role, never the application role.

| Table | Policy | Role | Why |
| --- | --- | --- | --- |
| `jobs` | `worker_claim` | `tracersaurus_worker` | the worker claims jobs of every tenant ([ADR 0006](../decisions/0006-job-queue.md)) |
| `change_log` | `owner_search` (`SELECT` only) | the owner that ran the migration | `search_change_log` uses the text index; it filters by `current_tenant_id()` and returns only IDs ([ADR 0025](../decisions/0025-audit-log-search.md)) |

If `change_log` gets another owner, run `ALTER POLICY owner_search ON change_log TO <new owner>`. Without it the search stays correct but reads every entry.

`purge_change_log` ([ADR 0027](../decisions/0027-change-history-retention.md)) needs no exception: it runs as the owner and removes old history one tenant at a time, under that tenant's policy.

## Adding a tenant table

In its own migration, right after `CREATE TABLE`:

```sql
CREATE TABLE projects (
  id        uuid NOT NULL DEFAULT gen_random_uuid(),
  tenant_id uuid NOT NULL REFERENCES tenants (id),
  name      text NOT NULL,
  PRIMARY KEY (tenant_id, id)
);
SELECT enable_tenant_rls('projects');
```

`enable_tenant_rls` enables and forces row-level security, creates the `tenant_isolation` policy and grants the application role its access. Foreign keys between tenant tables must be composite and include `tenant_id`, so no row can point into another tenant.

## The lint

`db::lint_schema` reads the catalog and fails if any table other than `tenants` and the migration bookkeeping lacks: a `tenant_id uuid NOT NULL` column, enabled and forced row-level security, an `ALL` policy that checks `tenant_id = current_tenant_id()`, or a `tenant_id` in each of its foreign keys. The infrastructure tests run it against a database migrated from scratch, so `make verify` fails when a migration adds an unprotected table.

## Tenants

The `tenants` table is the only table without a `tenant_id`. Names must match `^[A-Za-z][A-Za-z0-9_-]{1,61}[A-Za-z0-9]$` and are unique with exact case. The application role may read and insert; tenant creation uses the CLI.
