# ADR 0010: GraphQL facade

* Status: Proposed
* Date: 2026-12-12
* Approver: —

## Context

An outside proposal suggests exposing explicit domain queries (`searchReleases`, `forwardDependencies`, `impactedReleases`) through GraphQL (`async-graphql`), with batching (DataLoader) for nested fields, instead of letting clients trigger arbitrary deep joins.

The contract today is REST. [api/openapi.yaml](../../api/openapi.yaml) is the approved contract. The role check is generated from its `x-roles`. MCP tools mirror its operations. CI checks the code against it. The three proposed queries already exist as named REST operations (`getDependencyGraph`, `listPackageDependents`; the service-version dependents lookup is a known spec gap, task T0.6a).

## Options

**A. REST only.**
* One contract, one role matrix, one set of cross-tenant tests, one approval path.

**B. REST plus a read-only GraphQL endpoint for graph queries.**
* Needs its own approved schema file, the same use cases and the same role and tenant checks.
* Needs depth and complexity limits, introspection off in production, and a cross-tenant test per query.
* Doubles the contract surface, and adds query-cost risks (OWASP A01, A06).

## Recommendation

**A for v1.** The named queries are already covered by REST, and flexible nested reads are not a stated requirement. Revisit B if a client needs them and REST makes them costly.

## Decision

Pending approval.

## Consequences

If A: nothing to build. If B later: a new adapter crate, a schema contract with a drift check, and extra tasks in phase 8.
