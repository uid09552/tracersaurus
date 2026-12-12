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

## Decision

Pending approval.

## Consequences

If B: update the technology baseline in [ARCHITECTURE.md](../../ARCHITECTURE.md), the guardrail rule on raw SQL, task T1.3, the Dockerfile and CI (offline metadata), and the migration job.
