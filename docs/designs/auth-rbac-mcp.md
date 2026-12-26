# Design: authentication, roles, API keys, dev mode and MCP

* **Status:** Approved, revision 2. Approver: `uid09552`. Date: 2026-12-13. Recorded from the approver's statement in the working session ("Approved and merged") after the Goldfish review and the merge of [pull request 101](https://github.com/uid09552/tracersaurus/pull/101). The proposed answers in section 12 (questions 1 to 5) and the points in the review report's "What a person must decide" list are approved as written; question 6 keeps its defaults until the operator names the identity provider. The requirements in section 14 still need to be written and approved before code (guardrail G2).
* **Date:** 2026-12-12, revised 2026-12-13
* **Decisions:** the ADRs hold the options and the decision; this document is the design they implement. Approving this design confirms the answers recorded in section 12 and in [ADR 0003](../decisions/0003-authentication-and-roles.md) (authentication and roles), [ADR 0007](../decisions/0007-api-keys.md) (API keys), [ADR 0008](../decisions/0008-dev-mode.md) (dev mode) and [ADR 0009](../decisions/0009-mcp-adapter.md) (MCP). Where this document and an ADR differ, this revision says which one wins in section 13.
* **Related:** [concepts_brief.md](../../concepts_brief.md), [api/openapi.yaml](../../api/openapi.yaml), [security.md](../guardrails/security.md), [tasks.md](../../tasks.md), requirements [auth](../requirements/auth.md), [api-keys](../requirements/api-keys.md), [dev-mode](../requirements/dev-mode.md), [mcp](../requirements/mcp.md)
* **Review:** Goldfish review done on 2026-12-13 by three fresh-context reviewers (security and architecture, implementation readiness, zoom-out and comprehension). Report: [auth-rbac-mcp.md.review.md](auth-rbac-mcp.md.review.md). A review is evidence for the approver, not approval.
* **Phasing.** Delivery is in this order, each part usable on its own: (1) JWT, two roles, tenant selection (T1.5, T1.12, T1.13); (2) personal API keys (T4.3, T4.7); (3) MCP, read tools first, then write tools (T8b.x).

## 1. Summary

Tracersaurus has two roles, `user` and `viewer`. A signed JWT from the identity provider (OIDC) carries the tenant and the role. People create API keys for themselves in the settings page. Pipelines and MCP clients use those keys. An MCP server exposes every use case as a tool. A `--dev-mode` flag turns authorization off for local work and uses a fixed tenant named `demo`.

## 2. Goals and non-goals

**Goals**

* RBAC with two roles: `user` (read and write) and `viewer` (read only).
* The role comes from a JWT claim. The server never trusts a role sent by the client in any other way.
* API keys belong to a person, are created in the settings page, and never give more rights than their owner has.
* The MCP server offers every use case, read and write, with the same checks as REST.
* `--dev-mode` for local development with no identity provider.

**Non-goals**

* A tenant-admin role, groups or per-project permissions. All users of a tenant share one view (decided in the brief).
* Storing passwords or running an identity provider.
* Fine-grained scopes on API keys beyond the role in v1.

## 3. Roles

| Role | Can do |
| --- | --- |
| `viewer` | Read everything in the tenant: projects, services, versions, stages, schedule, dependencies, SBOMs, packages. Manage own API keys (read-only keys). |
| `user` | Everything `viewer` can, plus create and change projects, stages, stage rules, services, versions, stage events, dependencies, SBOMs, tags. Manage own API keys. |

* Every operation in `api/openapi.yaml` lists the roles allowed (`x-roles`). The check is central (middleware or extractor), by role and tenant, and denies by default.
* **Consequence to confirm:** with no admin role, any `user` can change stages and stage rules for a project. Stage changes are append-only and audited, so they can be traced to a person. If a tenant needs stage configuration restricted, a third role is needed (open question 1; proposed answer: not in v1).
* **Exception to the role check:** creating the caller's own user record at first sight (section 4) is a write made by a possibly `viewer` caller. It is the only one, and it touches only the caller's own record.

## 4. Authentication with JWT

The identity provider issues the token. Tracersaurus validates it on every request.

| Claim | Use | Configurable |
| --- | --- | --- |
| `iss`, `aud`, `exp`, `nbf`, signature, `kid` | Validated against the configured issuer and JWKS. Unknown `kid`, wrong audience, wrong issuer, expired or not-yet-valid tokens get 401. `exp` is required. | Issuer URL, audience |
| `sub` | The user's identity | — |
| Tenant claim | Must be a single string equal to a tenant `name` ([ADR 0015](../decisions/0015-tenant-provisioning.md)). Missing, not a string, or unknown tenant gets 403. The tenant never comes from a request parameter, header or body. | Claim name (default `tenant`) |
| Role claim | A string or an array of strings. Values are mapped to `user` or `viewer`; unknown values are **ignored**. If no known role remains, 403. If several remain, `user` wins. | Claim name (default `roles`) and an optional mapping from provider role names |

* Claim names may be a **dotted path** into nested claims (`realm_access.roles` for Keycloak). Defaults `tenant` and `roles` work for providers that can add custom claims.
* Algorithms: only asymmetric signatures. The algorithm comes from the matching JWKS key, never from the token header alone. `none` and shared-secret algorithms are rejected.
* The JWKS URL comes from configuration or OIDC discovery of the configured issuer, over HTTPS, with a timeout. Keys are cached and refreshed at most once a minute when an unknown `kid` appears. If the JWKS endpoint is down, cached keys are used for at most one hour; after that every token fails (fail closed).
* Clock skew allowed: 60 seconds for `exp` and `nbf`. The server enforces a maximum token lifetime (`exp - iat`, default 1 hour, configurable); a token with a longer life is rejected. Providers should issue tokens of 15 minutes or less.
* Only access tokens are accepted, not ID tokens (`typ` and `azp` are checked where the provider sets them).
* The tenant claim must come from a provider-controlled mapping, not from a user-editable profile attribute (runbook note, T1.19).
* Role changes at the identity provider take effect when the token expires.
* **User record.** The first request of a `(tenant, issuer, sub)` creates a user record with an upsert on that unique key, so two concurrent first requests produce one row. Each request with a JWT also updates the record's `display_name` (fallback: `sub` when the token has no name), `role` and `role_seen_at`. It is the one allowed write by a `viewer`.
* One identity provider serves all tenants in v1 (open question 2). A token carries exactly one tenant. A person who belongs to several tenants gets one token per tenant from the provider. Users are keyed on `(tenant, issuer, sub)`, so a second provider can be added later without changing data.
* **Failures that are not the caller's fault** (tenant lookup, database, JWKS) fail closed with 503 or 401, never with access.

## 5. API keys

Created per person, in the settings page of the UI (and through `POST /me/api-keys` after logging in).

**Format.** `trsk_<id>_<secret>`. The `id` is a short public identifier. The `secret` is 32 random bytes (from the operating system's secure random source), base32 encoded.

**Storage.** Only a hash of the secret is stored (SHA-256 is enough for 256 bits of randomness), with the `id`, the owner (`tenant_id`, `user_id`), name, role, creation time, expiry, last use and revoke time. The full key is shown once at creation.

**Rules**

* The key's role is `user` or `viewer` and cannot exceed the owner's role at creation. If the role is omitted it defaults to the owner's role.
* **The owner's role is the one stored on the user record at the owner's last JWT request** (`role`, `role_seen_at`, section 4). At each use the effective role is the lower of the key's role and that stored role. The key is rejected (401) if the owner's record is gone, has no role, or `role_seen_at` is older than `key_owner_max_staleness` (default 30 days). So a demoted owner's key keeps its higher rights for as long as the owner does not log in again, **at most 30 days**; a key whose owner left stops working after at most 30 days without a login. This is the accepted gap. Closing it sooner would need the server to ask the identity provider, which v1 does not do. (Proposed in this revision; the review flagged the earlier "current role" wording as untestable.)
* An expiry is required and must be in the future and at most 365 days ahead; the default offered by the UI is 90 days. Revocation takes effect at once.
* Keys cannot create or list keys. Key management needs a logged-in session (JWT). This stops a stolen pipeline key from minting new keys.
* A user lists and revokes only their own keys. Other users' keys are invisible (404).
* **Lookup.** The key `id` is looked up before the tenant is known, while row-level security returns nothing without a tenant. A `SECURITY DEFINER` function cannot read a forced-RLS table, so the lookup uses one small global table `api_key_index (id, tenant_id)` (no secret, no hash; insert-only for the application role) that gives the tenant for an `id`; everything after it, including the hash check and the throttled `last_used_at` update (at most once a minute per key), runs inside the tenant wrapper. This table is the only place that is read across tenants and has its own tenant-isolation test.
* **Identical failures.** A malformed key, an unknown `id`, a wrong secret, an expired or revoked key, a wrong tenant and an owner without a role all return the same 401 body. Unknown ids compare against a dummy hash so timing does not reveal them.
* The hash is computed and compared by Postgres (not constant time; the attacker cannot choose hash bits, and unknown ids do a dummy hash). Failed attempts are rate-limited per source address (and per `id` plus source), not per `id` alone, so someone who knows a key's public `id` cannot lock the pipeline out.
* Keys are never logged. The prefix `trsk_<id>` is the only part that appears in logs and the UI list.
* Sent as `X-API-Key: <key>` on REST; `Authorization: Bearer` on REST carries only a JWT. MCP clients send a key the same way: `Authorization: Bearer` never carries a key (decided in T8b.2). A request with both `X-API-Key` and `Authorization` is rejected with 400.
* The audit trail records the key `id` and the owner for every write (source `apiKey`, as in the contract; [ADR 0007](../decisions/0007-api-keys.md) says `ci` and is corrected in the same change).

**Endpoints and answers** (all under a JWT session or dev mode; a key gets 403)

| Call | Answers |
| --- | --- |
| `POST /me/api-keys` | 201 with the secret once. 400 for unknown fields. 403 if the caller is a `viewer` asking for role `user`. 422 for an `expiresAt` in the past or more than 365 days ahead, or an invalid name. 429 over the rate limit. The number of keys per user is limited (default 20, 422 with the limit named). |
| `GET /me/api-keys` | 200 with the caller's own keys, never the secret. |
| `DELETE /me/api-keys/{id}` | 204. Another user's key and an unknown id are 404. Revoking a key that is already revoked is 204 (idempotent). |

## 6. Dev mode

For local development and tests without an identity provider.

```sh
tracersaurus serve --dev-mode
```

**Behavior**

* No token or API key is checked. Every request runs as user `dev` with role `user` in the tenant named `demo`. The tenant is created on startup if missing.
* Data is stored and isolated like any other tenant. Row-level security still applies, so code paths behave the same.
* Optional `--dev-role viewer` runs the same way with the `viewer` role, so the UI and API can be tested for read-only behavior (open question 3).

**Safeguards** (dev mode turns the main security control off, so these are requirements, not suggestions)

1. The server refuses to start in dev mode unless every bind address is a loopback IP (`127.0.0.1`, `::1`). `0.0.0.0`, `::` and hostnames are refused. There is no override flag. In a container "loopback" is the container's own, so dev mode there is for the compose stack only if the port is published to the host's loopback.
2. The server refuses to start if an OIDC issuer is configured at the same time. Dev mode and a real identity provider are never mixed.
3. A warning is logged at startup and every 60 seconds: `DEV MODE: authorization is disabled`.
4. Every response carries `X-Tracersaurus-Dev-Mode: true`. `GET /me` returns `devMode: true` and `authMethod: dev`.
5. The UI shows a permanent banner when `devMode` is true.
6. The flag can only be set on the command line. There is no environment variable and no config file key, so a leaked or copied configuration cannot enable it.
7. The Docker image's entry point and the Helm chart never pass the flag. A chart test fails if any template contains `--dev-mode`.
8. The `demo` tenant name is reserved. Outside dev mode, a token with tenant `demo` is rejected, so data from a dev run is not reachable in a real deployment that reuses the database.
9. A web page in the developer's browser could call `localhost`. In dev mode the server accepts only the `Host` values `localhost`, `127.0.0.1` and `[::1]` and rejects requests with a foreign `Origin`, which blocks DNS rebinding and cross-site calls.
10. Dev mode creates a real user row `dev` in tenant `demo`. Tokens and API keys sent in dev mode are ignored, so keys created there are not usable outside it.
11. Tests: dev mode on a non-loopback address fails to start; dev mode with an issuer configured fails; a foreign `Host` or `Origin` is rejected; a normal start without the flag rejects unauthenticated requests.

The reserved-tenant rule in item 8 and the loopback rule in item 1 are the main protection against the usual accident, a dev flag left on in a shared environment.

## 7. MCP server

An adapter, like REST. It calls the same application use cases and gets no database access of its own.

**Transport.** Streamable HTTP at `/mcp` on the same service. Stdio is not offered in v1, because API keys and tenants make a networked service the normal case (open question 4).

**Authentication.** `Authorization: Bearer <JWT>` or an API key (`X-API-Key`). Dev mode applies here too. Role checks use the same central code as REST, **on every request**: nothing about the caller is cached in the MCP session, so a revoked key or a demoted owner stops working at once. The server validates the `Origin` header. In v1, MCP clients authenticate with API keys (a JWT also works for tooling). The OAuth discovery flow of the MCP specification (protected-resource metadata, audience-bound tokens) is **deferred**: it needs per-client registration at the identity provider, and API keys already give every client a path in. If JWTs are accepted on `/mcp`, they can have their own audience (`oidc_mcp_audience`, T8b.2) so a token for the REST API cannot be replayed there.

**Tool design**

* One tool per use case, with a JSON input schema generated from the same DTOs as REST. Names are verbs: `list_projects`, `record_stage_event`.
* Each tool declares whether it reads or writes (`readOnlyHint` and `destructiveHint` annotations, so clients can ask a person before a write). Write tools require role `user`. A `viewer` does not see write tools in the tool list, and calling one returns a JSON-RPC error with the same problem content as REST 403 (HTTP 401 and 403 are used at the transport for bad credentials).
* Results are structured JSON, capped in size, with `nextCursor` for more. Dependency graph results carry the `truncated` flag.
* Write tools that are not naturally idempotent take an `idempotencyKey` argument. It has the same meaning as the REST `Idempotency-Key` header, scoped to the tenant and the caller.
* Get tools (`get_project`, `get_service`, `get_service_version`, `get_stage_rules`, `get_package`) return the `etag`. The update tools never invent or default it: a missing `etag` is a 428 problem. After a 412 the assistant reads again and shows the person what changed before it writes again.
* Update tools (`update_project`, `update_service`, `update_service_version`, `update_package_tags`, `set_stage_rules`) take the `etag` argument from the preceding read and pass it as REST `If-Match`; a stale value is a 412 problem, a missing one 428. `put_service_version` takes it optionally. `update_service_version` can also archive a version (withdraw it without deleting history).
* Delete tools are limited to manual dependency links and train milestones ([ADR 0009](../decisions/0009-mcp-adapter.md)). Corrections to stage events use superseding events.
* The tool list is versioned in `api/mcp-tools.json`. CI checks it against the code like the OpenAPI drift check.

| Tool | Use case | REST operation | Needs role |
| --- | --- | --- | --- |
| `get_me` | Caller, tenant, role | `getMe` | viewer |
| `list_projects` | Search by name or label | `listProjects` | viewer |
| `get_project` | One project | `getProject` | viewer |
| `create_project` | Create | `createProject` | user |
| `update_project` | Rename, relabel, archive | `updateProject` | user |
| `list_stages` | Stages in order | `listStages` | viewer |
| `create_stage`, `update_stage`, `reorder_stages` | Stage configuration | `createStage`, `updateStage`, `reorderStages` | user |
| `get_staging_board` | Latest version per stage | `getStagingBoard` | viewer |
| `list_services`, `get_service` | Browse | `listServices`, `getService` | viewer |
| `create_service`, `update_service` | Register and change | `createService`, `updateService` | user |
| `get_stage_rules` | Mandatory or optional per stage | `getStageRules` | viewer |
| `set_stage_rules` | Replace rules | `setStageRules` | user |
| `list_service_versions`, `get_service_version` | Versions with stage status and notes | `listServiceVersions`, `getServiceVersion` | viewer |
| `put_service_version`, `update_service_version` | Create or change a version, release notes, tags | `putServiceVersion`, `updateServiceVersion` | user |
| `register_release` | Register a version, and optionally its release or plan at a stage, in one call | `registerRelease` | user |
| `list_stage_events` | History | `listStageEvents` | viewer |
| `record_stage_event` | Plan, release, skip, correct | `recordStageEvent` | user |
| `list_dependencies`, `get_dependency_graph` | Tree and graph | `listDependencies`, `getDependencyGraph` | viewer |
| `add_dependency`, `remove_dependency` | Link or unlink manually | `addDependency`, `removeDependency` | user |
| `list_sboms`, `get_sbom` | SBOM metadata and status | `listSboms`, `getSbom` | viewer |
| `upload_sbom` | Upload (content as text or base64, size-capped) | `uploadSbom` | user |
| `search_packages`, `get_package` | Asset search | `searchPackages`, `getPackage` | viewer |
| `update_package_tags` | Tags | `updatePackageTags` | user |
| `find_dependents` | Which service versions contain a package | `listPackageDependents` | viewer |
| `find_service_dependents` | Which service versions depend on a service version (impact analysis) | `listServiceVersionDependents` | viewer |
| `list_labels`, `list_tag_keys` | Labels and tag keys in use, for autocomplete | `listLabels`, `listTagKeys` | viewer |
| `get_schedule` | Planned and actual dates in a range | `getSchedule` | viewer |

API key management is not exposed through MCP (see section 5).

**Untrusted content.** Release notes, tags, descriptions and SBOM fields are written by people and pipelines. They reach an AI assistant through tool results and could contain instructions aimed at the assistant (prompt injection). Mitigations:

* Tool results put free text in clearly named string fields. The tool description tells the client to treat them as data.
* Output is size-capped per field and per result.
* Write tools can only do what their schema allows, and the caller's role and tenant still apply. A hijacked assistant can do what its key can do, no more. For this reason a team should give assistants a `viewer` key unless they need to write.
* Every tool call is logged with tool name, tenant, caller, key `id` and result size. Arguments that may hold secrets are not logged.

* A read-only assistant can still exfiltrate tenant data it can read if it has other tools; a `viewer` key limits writes, not reads.

**Limits.** Rate limits per key and per source address. Request size cap. A per-tenant quota applies to writes from MCP the same as from REST. The numbers are configuration with defaults in the HTTP layer (T1.6): result cap 1 MiB, field cap 64 KiB, request cap 1 MiB.

## 8. Settings page and API (changes to the contract)

These changes are **already in `api/openapi.yaml`** (T0.6 reviews that file); they are listed here so the design stays complete. The key `prefix` is `trsk_<id>`; the contract does not expose the owner's id ([ADR 0007](../decisions/0007-api-keys.md) fixes the id length).

* New: `GET /me/api-keys`, `POST /me/api-keys`, `DELETE /me/api-keys/{apiKeyId}` replace the tenant-wide `/api-keys` endpoints of the first draft of the contract. Only a logged-in session (or dev mode) may call them.
* `GET /me` gains `devMode` and `authMethod` (`jwt`, `apiKey`, `dev`).
* `Role` becomes `viewer` and `user`. Every `x-roles` list is rewritten to these two.
* The UI gets a settings page: profile and role (read-only), the list of my API keys, create key (name, role, expiry, shown once with a copy button), revoke key. See [DESIGN.md](../../DESIGN.md).

## 9. Security analysis (OWASP Top 10:2025)

| Category | Risk here | Control |
| --- | --- | --- |
| A01 Access control | A viewer writes. A key outgrows its owner. Cross-tenant access. | Central role check, deny by default. Key role capped by the owner's stored role, at most 30 days stale (section 5). The tenant comes only from the token or the key's owner. Row-level security. Cross-tenant tests over every REST operation and every MCP tool. |
| A02 Misconfiguration | Dev mode left on in a shared environment. | Safeguards in section 6. Chart test. Reserved `demo` tenant. |
| A04 Cryptographic failures | Weak keys or plaintext storage. | 256-bit random secrets from the OS, hash stored, constant-time compare, TLS. |
| A05 Injection | Prompt injection through stored text. SQL. | Section 7 mitigations. Parameterized queries. |
| A06 Insecure design | A stolen key creates more keys. | Keys cannot manage keys. Expiry (at most 365 days, 90 by default). Rate limits. |
| A07 Authentication failures | Forged or stale tokens. Key guessing. | Full claim validation, asymmetric signatures only, maximum token lifetime enforced, identical key failures, rate limits per source. The UI uses the authorization code flow with PKCE (T1.10), tokens in memory, no cookies, so no CSRF surface. |
| A09 Logging failures | Keys in logs. No audit of MCP actions. Denials unseen. | Only `trsk_<id>` is logged. Tool-call audit log. Denials (401, 403, 429) are audit events, so bursts can be alerted on (T1.9). |
| A10 Exceptional conditions | Unknown role value, tenant lookup, database or JWKS failure grants access. | Unknown values are ignored and no known role means no access; every other failure fails closed. |

## 10. Test plan (machine-checkable)

* **Tenant isolation:** the cross-tenant harness (T1.8) calls every REST operation and every MCP tool with a second tenant's token and key and expects 404; key lookup and `/me/api-keys` are scoped by tenant and owner; a query with no tenant set returns nothing ([ADR 0002](../decisions/0002-tenant-isolation.md), T1.4); the key-lookup function returns only its narrow columns.
* **Role matrix:** a generated test calls every REST operation and every MCP tool as `viewer`, as `user`, and without credentials, and compares the result with `x-roles`. A new operation without `x-roles` fails the build.
* **JWT:** valid; expired; not yet valid; wrong audience; wrong issuer; unknown `kid`; `alg: none`; algorithm confusion; token lifetime over the maximum; ID token instead of access token; missing, non-string and unknown tenant claim; missing role claim; unknown role value alone (403) and next to a known one (access); two roles (`user` wins); a nested claim path; concurrent first requests (one user row). Containerized identity provider in CI.
* **API keys:** create shows the secret once; list never shows it; revoked and expired keys get 401; a key cannot exceed the owner's role; after the owner is demoted and next logs in, the key loses the same rights; a key whose owner has not been seen for more than `key_owner_max_staleness` is rejected; a key cannot call `/me/api-keys`; a key never appears in logs (the test captures the log output and searches it for the secret); all key failures return the same 401; `X-API-Key` together with `Authorization` is 400; the error table in section 5 is covered case by case.
* **Dev mode:** the checks in section 6, including foreign `Host` and `Origin`.
* **MCP:** protocol conformance (initialize, list tools, call tool); a viewer's tool list has no write tools; results equal the REST results on the golden dataset; an oversize result is truncated with a flag; a release note containing instructions comes back as plain data.

## 11. Alternatives considered

* **Keep the earlier four roles** (viewer, editor, tenant-admin, ci-writer). Finer control, but more to test and explain. Rejected by the author in favor of two roles.
* **Tenant-wide pipeline keys created by an admin.** Rejected by the author: keys belong to people, which gives an owner for audit and a natural end of life.
* **Stdio-only MCP.** Simple for one developer, but it needs a local database connection and bypasses the service's tenant checks. Not offered in v1.
* **Dev mode as an environment variable.** Easier to leave on by accident. Rejected.
* **Dev mode as a compile-time feature.** Stronger (a production build cannot enable it), but the author asked for a flag. The safeguards in section 6 are the compromise. A compile-time feature can be added later if the safeguards prove weak.

## 12. Open questions and proposed answers

The review proposes these answers. They are **proposals until a person confirms them** in the pull request; an answer marked "deferred" names who decides.

| # | Question | Proposed answer |
| --- | --- | --- |
| 1 | A third role for stage configuration? | **No, not in v1.** Two roles were decided in the brief. Stage and rule changes are append-only and audited. Revisit when a tenant asks (owner: product). |
| 2 | One identity provider or one per tenant? Several tenants per person? | **One provider for all tenants in v1.** A token carries exactly one tenant; a person in several tenants gets one token per tenant. Users are keyed on `(tenant, issuer, sub)` so per-tenant providers can be added later without a data change. |
| 3 | `--dev-role viewer`? | **Yes.** It only lowers rights and makes read-only behavior testable without Keycloak. |
| 4 | Stdio transport for MCP? | **Not in v1.** If needed later, a thin proxy to `/mcp` with an API key, never direct database access (owner: product, T8b). |
| 5 | Confirmation argument on MCP writes? | **No.** An injected model sets `confirm: true` itself, so it is false assurance. The controls are the key role, `viewer` keys for assistants by default, and `destructiveHint` annotations so clients ask a person. May be revisited in T8b.10. |
| 6 | Claim names and provider role names? | **Needs your answer.** Default `tenant` and `roles`, with a dotted path (`realm_access.roles` for Keycloak, `roles` for Entra, `groups` for Okta) and an optional role-name mapping. The tenant claim needs a custom mapper at every provider. Until you name the provider, v1 works with the Keycloak and Auth0 examples (T1.19). |

## 13. Where this document and an ADR differ

This revision resolves four differences, and the same change updates the ADRs once a person approves it:

* **Unknown role values:** ignored if a known role is present (ADR 0003 wins over the first draft of this design).
* **Owner's role for keys:** the stored role from the owner's last JWT request, at most `key_owner_max_staleness` old (this revision adds the bound; ADR 0007 had the gap without a bound).
* **Audit source of key writes:** `apiKey`, as in the contract; ADR 0007's `ci` is corrected.
* **Lifetime:** the key default is 90 days, the maximum stays 365.

## 14. Requirement traceability

Each rule belongs to a requirement in `docs/requirements/` ([auth](../requirements/auth.md), [api-keys](../requirements/api-keys.md), [dev-mode](../requirements/dev-mode.md), [mcp](../requirements/mcp.md)). Rules introduced or tightened by this revision need new or changed requirements and scenarios before code, which a person approves (guardrail G2): token lifetime limit and JWKS rules, nested claim paths, the user-record upsert, key owner staleness and the 30-day bound, identical 401 for key failures, the key error table, dev-mode `Host` and `Origin` checks and the `dev` user row, MCP per-request authorization and `Origin` validation. The requirements are not edited here.
