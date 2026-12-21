# ADR 0015: Tenant provisioning

* Status: Proposed
* Date: 2026-12-12
* Approver: —
* Task: T0.10, [#16](https://github.com/uid09552/tracersaurus/issues/16)
* Name rules are updated by [ADR 0021](0021-tenant-name-characters.md); the
  original recommendation below is retained for context.

## Context

Every request runs in one tenant, taken from the token's tenant claim ([ADR 0003](0003-authentication-and-roles.md)) and enforced by row-level security ([ADR 0002](0002-tenant-isolation.md)). Something must create the tenant row before its users can log in. There are 10 to 20 tenants, added rarely, by the people who run the deployment. There is no admin role (two roles only), and `demo` is reserved for dev mode ([ADR 0008](0008-dev-mode.md)).

## Options

**A. CLI command run by an operator: `tracersaurus tenant create <name>`.**
* Runs where the database credentials already are (a Kubernetes Job or `kubectl exec`), so no new network surface and no new role. Audited by the deployment's own logs and by a row in the database.

**B. Create the tenant on first login from the token claim.**
* No operator step. Any identity-provider misconfiguration (a typo in a claim, a new group) silently creates a tenant; tenant creation becomes reachable from the internet.

**C. An operator REST API** (`POST /admin/tenants`).
* Scriptable remotely. Needs a third role or a separate credential, a new trust boundary and its tests. Not justified for 20 tenants.

## Recommendation

**A.**

**Who.** Only someone who can run the image with the application database credentials (a cluster operator). The command connects as the application role of ADR 0002; inserting into `tenants` is granted to that role, and the command is the only code path that does it.

**Name rules.** The name is what the token's tenant claim carries, compared exactly.
* 3 to 63 characters, lowercase ASCII letters, digits and `-`, starting with a letter and not ending with `-` (`^[a-z][a-z0-9-]{1,61}[a-z0-9]$`). Same shape as a DNS label, so it is safe in logs, URLs and metric labels.
* Unique across the deployment (unique index on `name`).
* Reserved: `demo` (dev mode only). Also reserved for future use: `admin`, `system`, `default`, `public`. `tenant create demo` fails outside dev mode with a message naming the rule.
* An optional `--display-name` (free text, up to 200 characters) is shown in the UI.

**Mapping from the token.** The tenant claim (default name `tenant`, configurable) must equal a tenant `name` exactly. No lowercasing or trimming is done, so `Acme` does not match `acme`; a token for an unknown tenant gets 403 and a log entry with the claimed name truncated to 63 characters.

**Behavior of the command.**
* `tenant create <name> [--display-name <text>]`: creates the row and prints its ID; exit 0. If the name exists: exit 1 with "tenant already exists", nothing changed (so a Job that runs twice fails loudly rather than silently).
* `tenant list`: names, IDs, creation times.
* Each run logs a structured event (`tenant.created`, name, ID, operator identity from `USER` or the Kubernetes service account if available).
* Nothing else is created: projects get their default stages when they are created (T2.1), and users appear at first login.

**Deletion and export.** Deferred to "Retention and export" in tasks.md, which must be decided before release 0.1.0 (T9.5). Until then there is no delete command; an operator who must remove a tenant does it with a reviewed SQL script under the owner role, outside the application. ADR 0001's append-only rules hold for the life of a tenant.

## Decision

Pending approval.

## Consequences

* **Security.** No network path creates tenants (A01, A06). A mistyped claim fails closed with 403 instead of creating data. The reserved names protect dev data (ADR 0008, safeguard 8).
* **Operations.** Adding a tenant is a documented runbook step: create the tenant, then configure the identity provider to emit the claim. The Helm chart offers an optional one-shot Job for it (T1.11).
* **Contract.** No API change: T0.6a item 8 is closed as "no endpoint needed". `GET /me` keeps returning the tenant name.
* **Rollout.** T1.13 implements the command and its tests: tenant created; a token for it works; a token for an unknown tenant gets 403; `demo` rejected outside dev mode; invalid names rejected; second create of the same name fails.
