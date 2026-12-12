# ADR 0011: Persistence library, Diesel or sqlx

* Status: Proposed
* Date: 2026-12-12
* Approver: —

## Context

The approved baseline is Diesel with `diesel-async` and `diesel_migrations`, with raw SQL allowed only for setting the tenant and for recursive graph queries. An outside proposal suggests `sqlx` with compile-time checked queries (`query!`, `query_as!`) for the recursive queries and search.

The product is SQL-heavy where it matters (graph traversal, search), and plain CRUD elsewhere. Both libraries work with the tenant wrapper that sets the row-level security context per transaction. One library per concern: the two must not be mixed.

## Options

**A. Keep Diesel.**
* Strong DSL for CRUD. Raw SQL (`sql_query`) in two reviewed modules, which the compiler does not check.
* Docs, tasks and guardrails already assume it.

**B. Switch the whole persistence layer to `sqlx` and `sqlx migrate`.**
* Compile-time checking of the recursive and search SQL.
* Builds need a database, or committed offline metadata (`.sqlx/`), so local and CI builds change.
* Weaker for plain CRUD. Migration tooling changes.

## Recommendation

**Decide before task T1.3**, because switching after the first migrations is expensive. If the team expects the graph and search SQL to change often, B reduces the risk of runtime SQL errors. If CRUD dominates and the two raw-SQL modules stay small, A is cheaper.

**A (keep Diesel)**, proposed with T0.7 on 2026-12-12. Most of the API is CRUD (projects, stages, services, versions, events, keys), where Diesel's typed DSL and schema file catch more mistakes than `sqlx` without a live database. The raw SQL is limited to the tenant `set_config` (ADR 0002) and the recursive graph queries (ADR 0004). To close the gap B would fill, those queries live in one reviewed module each and are covered by integration tests against a real Postgres (ADR 0014, C1) and by the golden dataset (T0.5). Versions checked on crates.io: `diesel` 2.4.1 and `diesel-async` 0.10.1 (MIT OR Apache-2.0, both released 2026-12); `sqlx` 0.9.1 (MIT OR Apache-2.0, 2026-11).

## Decision

Pending approval.

## Consequences

If B: update the technology baseline in [ARCHITECTURE.md](../../ARCHITECTURE.md), the guardrail rule on raw SQL, task T1.3, the Dockerfile and CI (offline metadata), and the migration job.
