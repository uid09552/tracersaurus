# Architecture decision records

An ADR records one decision: context, options, the decision, and consequences. It is written **before** the work it allows. When an ADR is required, see [architecture guardrails](../guardrails/architecture.md#architecture-decisions). A person approves each ADR. Never write one to justify work that was already done.

**Status:** `Proposed` (options and a recommendation, nothing decided), `Accepted`, `Rejected`, `Superseded by ADR NNNN`.

**Template**

```markdown
# ADR NNNN: <title>
* Status: Proposed | Accepted | Rejected | Superseded by ADR NNNN
* Date: YYYY-MM-DD
* Approver: <name, when accepted>

## Context
## Options
## Decision
## Consequences (security, operations, migration and rollout)
```

## Index

| ADR | Topic | Task letter | Status |
| --- | --- | --- | --- |
| [0001](0001-domain-model.md) | Domain model | T0.2 | Accepted |
| 0002 to 0009 | Tenant isolation (a), authentication and roles (b), graph in Postgres (c), SBOM crates (d), job queue (e), API keys (f), dev mode (g), MCP adapter (h) | T0.7 | Not written |
| [0010](0010-graphql-facade.md) | GraphQL facade (i) | T0.7 | Proposed |
| [0011](0011-persistence-library.md) | Persistence library: Diesel or `sqlx` (j) | T0.7 | Proposed |
| 0012, 0013 | Search indexes and graph extension trigger (k), gateway (l), test tooling (m) | T0.7 | Not written |
