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
| [0002](0002-tenant-isolation.md) | Tenant isolation with row-level security (a) | T0.7 | Proposed |
| [0003](0003-authentication-and-roles.md) | Authentication with OIDC and JWT, two roles (b) | T0.7 | Proposed |
| [0004](0004-graph-in-postgres.md) | Dependency graph in Postgres, trigger for a graph extension (c) | T0.7 | Proposed |
| [0005](0005-sbom-parsing.md) | SBOM parsing (d) | T0.7 | Proposed |
| [0006](0006-job-queue.md) | Job queue in Postgres (e) | T0.7 | Proposed |
| [0007](0007-api-keys.md) | API keys per user (f) | T0.7 | Proposed |
| [0008](0008-dev-mode.md) | Dev mode and its safeguards (g) | T0.7 | Proposed |
| [0009](0009-mcp-adapter.md) | MCP adapter (h) | T0.7 | Proposed |
| [0010](0010-graphql-facade.md) | GraphQL facade (i): recommended no for v1 | T0.7 | Proposed |
| [0011](0011-persistence-library.md) | Persistence library (j): recommended Diesel | T0.7 | Proposed |
| [0012](0012-search-indexes.md) | Search with `pg_trgm` and `tsvector` (k) | T0.7 | Proposed |
| [0013](0013-gateway.md) | Apache APISIX gateway (l) | T0.7 | Accepted |
| [0014](0014-test-first-tooling.md) | Test-first practice and BDD tooling (m) | T0.7 | Proposed |
| [0015](0015-tenant-provisioning.md) | Tenant provisioning | T0.10 | Proposed |
| [0016](0016-ui-library-siemens-ix.md) | UI library: Siemens iX instead of Angular Material | UI shell | Proposed |
| [0017](0017-https-for-identity-provider-keys.md) | HTTPS for the identity provider key set | T1.5 | Accepted |
| [0018](0018-release-trains-and-milestones.md) | Release trains and milestones | T4.8 | Accepted |
| [0019](0019-calendar-without-library.md) | The release calendar without a calendar library | T5.2 | Accepted |
| [0020](0020-gateway-oidc-login.md) | OIDC login at the gateway (confidential client, session cookie, token forwarded) | — | Accepted |
| [0021](0021-tenant-name-characters.md) | Tenant names with uppercase letters and underscores | — | Accepted |
| [0022](0022-permanent-project-deletion.md) | Permanent deletion of an archived project | — | Proposed |
| [0023](0023-change-history.md) | Change history recorded by the database | — | Accepted |
| [0024](0024-current-stage-status.md) | Current stage status for reads at large scale | — | Accepted |
| [0025](0025-audit-log-search.md) | Text search in the audit log through a narrow database function | — | Proposed |
| [0026](0026-swagger-ui.md) | Swagger UI for the API contract, served by the backend | — | Proposed |
| [0027](0027-change-history-retention.md) | Retention of the change history | — | Accepted |
| [0028](0028-outbound-webhooks.md) | Outbound webhooks to hosts the operator allows | — | Accepted |

Thirteen topics (a) to (m) need numbers 0002 to 0014; the earlier plan's range 0002 to 0013 was one short.
