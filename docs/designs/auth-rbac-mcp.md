# Design: authentication, roles, API keys, dev mode and MCP

* **Status:** Draft. Not approved. Changes authentication and authorization, so it needs human approval and an ADR before code (guardrails G1, G3, G7).
* **Date:** 2026-12-12
* **Related:** [concepts_brief.md](../../concepts_brief.md), [api/openapi.yaml](../../api/openapi.yaml), [security.md](../guardrails/security.md), [tasks.md](../../tasks.md)
* **Review:** Run the `goldfish` skill on this document before approval.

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
* **Consequence to confirm:** with no admin role, any `user` can change stages and stage rules for a project, and any `user` can see key metadata only for their own keys. If you want stage configuration restricted, a third role is needed (open question 1).

## 4. Authentication with JWT

The identity provider issues the token. Tracersaurus validates it on every request.

| Claim | Use | Configurable |
| --- | --- | --- |
| `iss`, `aud`, `exp`, `nbf`, signature, `kid` | Validated against the configured issuer and JWKS. Unknown `kid`, wrong audience or expired tokens get 401. | Issuer URL, audience |
| `sub` | The user's identity within the tenant | — |
| Tenant claim | Selects exactly one tenant. Missing or unknown tenant gets 403. | Claim name (default `tenant`) |
| Role claim | `user` or `viewer`. A missing role means no access (403). An unknown value means no access. If several roles are present, the highest known role wins. | Claim name (default `roles`) and an optional mapping from provider role names |

* Algorithms: only asymmetric signatures from the issuer's JWKS. `none` and shared-secret algorithms are rejected.
* Role changes at the identity provider take effect when the token expires. Token lifetime is short (recommended 15 minutes or less) and configurable.
* On first sight of a `(tenant, sub)` pair the server stores a user record (display name from the token). This is needed to own API keys.
* Open question 2: one identity provider for all tenants, or one per tenant.

## 5. API keys

Created per person, in the settings page of the UI (and through `POST /me/api-keys` after logging in).

**Format.** `trsk_<id>_<secret>`. The `id` is a short public identifier. The `secret` is 32 random bytes (from the operating system's secure random source), base32 encoded.

**Storage.** Only a hash of the secret is stored (SHA-256 is enough for 256 bits of randomness), with the `id`, the owner (`tenant_id`, `user_id`), name, role, creation time, expiry, last use and revoke time. The full key is shown once at creation.

**Rules**

* The key's role is `user` or `viewer` and cannot exceed the owner's role at creation.
* At each use the effective role is the lower of the key's role and the owner's current role. If the owner no longer exists in the tenant or has no role, the key is rejected. A key never outlives its owner's access.
* An expiry is required, at most 365 days ahead. Revocation takes effect at once.
* Keys cannot create or list keys. Key management needs a logged-in session (JWT). This stops a stolen pipeline key from minting new keys.
* A user lists and revokes only their own keys. Other users' keys are invisible (404).
* Comparison of the hash is constant time. Failed attempts are rate-limited per source and per key `id`.
* Keys are never logged. The prefix `trsk_<id>` is the only part that appears in logs and the UI list.
* Sent as `X-API-Key: <key>` on REST. MCP clients may also send `Authorization: Bearer <key>`.
* The audit trail records the key `id` and the owner for every write (source `apiKey`).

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

1. The server refuses to start in dev mode unless every bind address is loopback. There is no override flag.
2. The server refuses to start if an OIDC issuer is configured at the same time. Dev mode and a real identity provider are never mixed.
3. A warning is logged at startup and on a fixed interval: `DEV MODE: authorization is disabled`.
4. Every response carries `X-Tracersaurus-Dev-Mode: true`. `GET /me` returns `devMode: true` and `authMethod: dev`.
5. The UI shows a permanent banner when `devMode` is true.
6. The flag can only be set on the command line. There is no environment variable and no config file key, so a leaked or copied configuration cannot enable it.
7. The Docker image's entry point and the Helm chart never pass the flag. A chart test fails if any template contains `--dev-mode`.
8. The `demo` tenant name is reserved. Outside dev mode, a token with tenant `demo` is rejected, so data from a dev run is not reachable in a real deployment that reuses the database.
9. Tests: dev mode on a non-loopback address fails to start; dev mode with an issuer configured fails; a normal start without the flag rejects unauthenticated requests.

The reserved-tenant rule in item 8 and the loopback rule in item 1 are the main protection against the usual accident, a dev flag left on in a shared environment.

## 7. MCP server

An adapter, like REST. It calls the same application use cases and gets no database access of its own.

**Transport.** Streamable HTTP at `/mcp` on the same service. Stdio is not offered in v1, because API keys and tenants make a networked service the normal case (open question 4).

**Authentication.** `Authorization: Bearer <JWT>` or an API key (`X-API-Key` or `Authorization: Bearer trsk_...`). Dev mode applies here too. Role checks use the same central code as REST.

**Tool design**

* One tool per use case, with a JSON input schema generated from the same DTOs as REST. Names are verbs: `list_projects`, `record_stage_event`.
* Each tool declares whether it reads or writes. Write tools require role `user`. A `viewer` does not see write tools in the tool list, and calling one returns an error.
* Results are structured JSON, capped in size, with `nextCursor` for more. Dependency graph results carry the `truncated` flag.
* Write tools that are not naturally idempotent take an `idempotencyKey` argument, like REST.
* There are no delete tools. Corrections use superseding stage events. Only manual dependency links can be removed.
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
| `list_stage_events` | History | `listStageEvents` | viewer |
| `record_stage_event` | Plan, release, skip, correct | `recordStageEvent` | user |
| `list_dependencies`, `get_dependency_graph` | Tree and graph | `listDependencies`, `getDependencyGraph` | viewer |
| `add_dependency`, `remove_dependency` | Link or unlink manually | `addDependency`, `removeDependency` | user |
| `list_sboms`, `get_sbom` | SBOM metadata and status | `listSboms`, `getSbom` | viewer |
| `upload_sbom` | Upload (content as text or base64, size-capped) | `uploadSbom` | user |
| `search_packages`, `get_package` | Asset search | `searchPackages`, `getPackage` | viewer |
| `update_package_tags` | Tags | `updatePackageTags` | user |
| `find_dependents` | Which service versions contain a package | `listPackageDependents` | viewer |
| `get_schedule` | Planned and actual dates in a range | `getSchedule` | viewer |

API key management is not exposed through MCP (see section 5).

**Untrusted content.** Release notes, tags, descriptions and SBOM fields are written by people and pipelines. They reach an AI assistant through tool results and could contain instructions aimed at the assistant (prompt injection). Mitigations:

* Tool results put free text in clearly named string fields. The tool description tells the client to treat them as data.
* Output is size-capped per field and per result.
* Write tools can only do what their schema allows, and the caller's role and tenant still apply. A hijacked assistant can do what its key can do, no more. For this reason a team should give assistants a `viewer` key unless they need to write.
* Every tool call is logged with tool name, tenant, caller, key `id` and result size. Arguments that may hold secrets are not logged.

**Limits.** Rate limits per key. Request size cap. A per-tenant quota applies to writes from MCP the same as from REST.

## 8. Settings page and API (changes to the contract)

* New: `GET /me/api-keys`, `POST /me/api-keys`, `DELETE /me/api-keys/{apiKeyId}` replace the tenant-wide `/api-keys` endpoints. Only a logged-in session (or dev mode) may call them.
* `GET /me` gains `devMode` and `authMethod` (`jwt`, `apiKey`, `dev`).
* `Role` becomes `viewer` and `user`. Every `x-roles` list is rewritten to these two.
* The UI gets a settings page: profile and role (read-only), the list of my API keys, create key (name, role, expiry, shown once with a copy button), revoke key. See [DESIGN.md](../../DESIGN.md).

## 9. Security analysis (OWASP Top 10:2025)

| Category | Risk here | Control |
| --- | --- | --- |
| A01 Access control | A viewer writes. A key outgrows its owner. Cross-tenant access. | Central role check, deny by default. Key role capped by owner's current role. Row-level security. Cross-tenant tests over every REST operation and every MCP tool. |
| A02 Misconfiguration | Dev mode left on in a shared environment. | Safeguards in section 6. Chart test. Reserved `demo` tenant. |
| A04 Cryptographic failures | Weak keys or plaintext storage. | 256-bit random secrets from the OS, hash stored, constant-time compare, TLS. |
| A05 Injection | Prompt injection through stored text. SQL. | Section 7 mitigations. Parameterized queries. |
| A06 Insecure design | A stolen key creates more keys. | Keys cannot manage keys. Short expiry. Rate limits. |
| A07 Authentication failures | Forged or stale tokens. | Full claim validation, asymmetric signatures only, short lifetime. |
| A09 Logging failures | Keys in logs. No audit of MCP actions. | Only `trsk_<id>` is logged. Tool-call audit log. |
| A10 Exceptional conditions | Unknown role value grants access. | Unknown or missing role means no access. |

## 10. Test plan (machine-checkable)

* **Role matrix:** a generated test calls every REST operation and every MCP tool as `viewer`, as `user`, and without credentials, and compares the result with `x-roles`. A new operation without `x-roles` fails the build.
* **JWT:** valid; expired; wrong audience; wrong issuer; unknown `kid`; `alg: none`; missing tenant claim; missing role claim; unknown role value; two roles. Containerized identity provider in CI.
* **API keys:** create shows the secret once; list never shows it; revoked and expired keys get 401; a key cannot exceed the owner's role; after the owner is demoted the key loses the same rights; a key cannot call `/me/api-keys`; a key never appears in logs.
* **Dev mode:** the nine checks in section 6.
* **MCP:** protocol conformance (initialize, list tools, call tool); a viewer's tool list has no write tools; results equal the REST results on the golden dataset; an oversize result is truncated with a flag; a release note containing instructions comes back as plain data.

## 11. Alternatives considered

* **Keep the earlier four roles** (viewer, editor, tenant-admin, ci-writer). Finer control, but more to test and explain. Rejected by the author in favor of two roles.
* **Tenant-wide pipeline keys created by an admin.** Rejected by the author: keys belong to people, which gives an owner for audit and a natural end of life.
* **Stdio-only MCP.** Simple for one developer, but it needs a local database connection and bypasses the service's tenant checks. Not offered in v1.
* **Dev mode as an environment variable.** Easier to leave on by accident. Rejected.
* **Dev mode as a compile-time feature.** Stronger (a production build cannot enable it), but the author asked for a flag. The safeguards in section 6 are the compromise. A compile-time feature can be added later if the safeguards prove weak.

## 12. Open questions

1. Is it acceptable that any `user` can change stage configuration, or is a third role needed?
2. One identity provider for all tenants, or one per tenant? Can a person belong to several tenants?
3. Should dev mode offer `--dev-role viewer` for testing read-only behavior?
4. Is stdio transport needed later, for local clients without network access?
5. Should write tools over MCP need an extra confirmation (for example a `confirm: true` argument) because assistants can act on injected text?
6. Which claim names and provider role names does your identity provider use? This sets the defaults.
