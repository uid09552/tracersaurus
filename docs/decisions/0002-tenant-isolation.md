# ADR 0002: Tenant isolation with Postgres row-level security

* Status: Proposed
* Date: 2026-12-12
* Approver: —
* Task: T0.7 (a), [#12](https://github.com/uid09552/tracersaurus/issues/12)

## Context

Tracersaurus serves 10 to 20 tenants from one deployment ([README](../../README.md)). Tenant isolation is invariant 1 of [ADR 0001](0001-domain-model.md): every row belongs to one tenant, the tenant comes only from the validated token or the API key's owner, and references between rows carry the tenant. The [concepts brief](../../concepts_brief.md) (blocker 4) asks for isolation that is specified and testable, because agent-written code will sooner or later forget a `WHERE tenant_id = …`.

## Options

**A. Shared schema, `tenant_id` on every table, enforced by row-level security (RLS).**
* The database refuses cross-tenant reads and writes even when a query forgets the filter.
* Needs discipline: `FORCE ROW LEVEL SECURITY`, an application role that does not own the tables and has no `BYPASSRLS`, and the tenant set per transaction.

**B. Shared schema, filter in application code only.**
* Simplest. One missed filter leaks data. Nothing in the database stops it.

**C. Schema per tenant.**
* Strong separation. Migrations run 20 times, connection routing by tenant, and cross-tenant tests still needed for the routing.

**D. Database or instance per tenant.**
* Strongest separation. Highest operating cost for 10 to 20 small tenants.

## Recommendation

**A**, with these rules:

1. Every table except `tenants` has `tenant_id uuid not null` as the first column of its primary key and of every index used for lookups.
2. Every such table has `ENABLE` and `FORCE ROW LEVEL SECURITY` and one policy `USING (tenant_id = current_setting('app.tenant_id')::uuid) WITH CHECK (same)`. A missing setting raises an error, so a query with no tenant returns nothing and writes nothing.
3. Foreign keys between tenant tables are composite and include `tenant_id`, so no row can point into another tenant.
4. Two database roles: the **owner** (runs migrations only) and the **application** role (no ownership, no `BYPASSRLS`, no `SUPERUSER`). `serve`, `worker` and `tenant create` connect as the application role; `migrate` as the owner.
5. One transaction wrapper in the infrastructure crate is the only way to get a connection for tenant data. It begins a transaction and runs `SELECT set_config('app.tenant_id', $1, true)` (transaction-local, so a pooled connection never keeps a tenant). There is no other path.
6. The `tenants` table is readable by the application role only through `tenant create` and the token-to-tenant lookup (ADR 0015).
7. A schema lint (T1.4) fails the build if any table other than `tenants` lacks `tenant_id`, `FORCE`, or a policy, or if a foreign key between tenant tables leaves out `tenant_id`.

## Decision

Pending approval.

## Consequences

* **Security (A01).** Isolation holds even when application code is wrong. Tests: a query with no tenant set returns zero rows; a write with another tenant's ID fails; the cross-tenant harness (T1.8) gets 404 on every operation with a second tenant's token.
* **Operations.** One schema, one migration run. Backups and restores are per database, not per tenant; tenant export is ADR 0015.
* **Performance.** The policy adds a predicate that matches the leading index column, so plans keep using indexes. T9.1 measures it.
* **Rollout.** T1.3 creates the two roles; T1.4 adds the wrapper and the lint before the first tenant table.
