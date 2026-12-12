# ADR 0004: Dependency graph in Postgres

* Status: Proposed
* Date: 2026-12-12
* Approver: —
* Task: T0.7 (c), [#12](https://github.com/uid09552/tracersaurus/issues/12)

## Context

The key questions 2 and 3 ([ADR 0001](0001-domain-model.md)) need forward ("what does this version contain") and backward ("which versions contain this package") traversal, with cycle detection and the scoping rule of the [glossary](../requirements/00-glossary.md#5-what-contains-means-req-dep-001): from a package reached through SBOM revision R, follow only edges R states. Scale: about 40,000 services in all tenants and low millions of edges.

## Options

**A. Postgres tables plus `WITH RECURSIVE … CYCLE`** (Postgres 14+).
* One datastore, full ACID and MVCC, row-level security applies (ADR 0002).
* Deep or wide traversals can be slow; needs caps and good indexes.

**B. A graph database (Neo4j or similar) next to Postgres.**
* Fast traversals. A second store to sync, back up and isolate by tenant; Community Edition has weak multi-tenancy. Rejected in the brief.

**C. A Postgres graph extension (pgGraph, Apache AGE).**
* Faster traversals inside Postgres. Extension to install everywhere, coupling to the Postgres version, row-level security to re-verify. AGE uses its own storage.

**D. A precomputed closure table.**
* Fast reads; writes and SBOM re-parses must rebuild it. Useful as an index for reverse lookup (T8.2), not as the source of truth.

## Recommendation

**A** as the single source of truth, with:

* Edge tables indexed in both directions, `tenant_id` first (`(tenant_id, from_id)` and `(tenant_id, to_id)`).
* Candidates pre-filtered (tenant, stage, search) before recursing; the stage filter runs inside the query.
* Caps as in the contract: `depth` (default 3, maximum 10), `maxNodes` (default 1,000, maximum 5,000) with `truncated: true`, and a statement timeout of 5 seconds for graph queries.
* `CYCLE … SET is_cycle USING path` so a link already on the path is not followed again.
* Only named queries (`getDependencyGraph`, `listPackageDependents`, the service-version dependents operation from T0.6a). Clients cannot pass joins or depths beyond the caps.
* A flattened index (D) for reverse lookup is allowed in T8.2 if measurements need it, rebuilt from the tables.

**Trigger for reconsidering.** If T9.1, at 10 times the stated scale and after index and query tuning, misses the latency limits for graph or dependents queries (p95 over 500 ms), write a new ADR comparing C (pgGraph first, AGE second) and D. Search indexes are ADR 0012.

## Decision

Pending approval.

## Consequences

* **Security.** A06: caps and timeouts bound the work per request. A01: RLS applies to recursive queries like any other.
* **Operations.** Nothing extra to run.
* **Rollout.** T6.3 implements the graph query; T9.1 measures it.
