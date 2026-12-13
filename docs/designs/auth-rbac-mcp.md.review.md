# Goldfish review: auth-rbac-mcp.md

* **Date:** 2026-12-13
* **Reviewed:** [auth-rbac-mcp.md](auth-rbac-mcp.md) as of 2026-12-12 (first draft), against the guardrails, ADRs 0002, 0003, 0007, 0008, 0009, 0015, the requirements, `api/openapi.yaml` and `tasks.md`.
* **Reviewers:** three fresh-context reviewers with no conversation history: security and architecture; implementation readiness; zoom-out and comprehension. Each read and reported; none edited.
* **Outcome:** blockers found (below). Revision 2 of the design resolves them as **proposals**. This report is evidence for a person's decision, not approval.

## Blockers

| # | Finding | Found by | Disposition |
| --- | --- | --- | --- |
| B1 | "The owner's current role" for API keys is undefined: ADR 0007 stores the role from the owner's last login, so a demoted owner's key keeps full rights until the next login or the key expires (up to 365 days). The planned test ("after demotion the key loses the same rights") cannot pass, and "a key never outlives its owner's access" is false. | all three | Revision 2, section 5: role and `role_seen_at` on the user record, key rejected after 30 days without a login (`key_owner_max_staleness`), default key life 90 days, tests rewritten. **A person must accept the 30-day bound** or ask for a provider lookup. |
| B2 | Role claim: the design says an unknown value means no access; ADR 0003 ignores unknown values when a known one is present (`["viewer","bogus"]`). Claim shapes (string or array, nested paths), the role-mapping syntax and `nbf` leeway were undefined. | readiness, zoom-out, security | Section 4: ADR 0003 wins; claim shapes, dotted paths, 60-second skew defined; table-driven tests listed. |
| B3 | Cross-tenant tests and the tenant-isolation rules were missing from the test plan; the tenant must come only from the token or the key's owner. | security | Section 4 and section 10 now state both; the harness is T1.8. |
| B4 | API key lookup happens before the tenant is known, but row-level security returns zero rows without a tenant. The likely shortcut is a privileged path. | security | Section 5: one narrow `SECURITY DEFINER` function, everything else inside the tenant wrapper, its own isolation test. **Needs an ADR 0007 decision by a person** because it adds a cross-tenant read path. |
| B5 | First-login user record: no upsert, no unique key, no display-name fallback, and a `viewer` writing the record contradicts the role check. | readiness, security | Section 4 and section 3: upsert on `(tenant, issuer, sub)`, fallback to `sub`, named as the one allowed exception. |
| B6 | Status codes and bodies for key create, list and revoke, and for key failures, were not specified. | readiness | Section 5: error table; all key failures return the same 401. |
| B7 | The design never links the four ADRs that are still "Proposed"; unclear which document is authoritative. | zoom-out | Header: decisions line, and section 13 listing the four differences and which side wins. |
| B8 | No requirement IDs or scenarios are tied to the rules. | readiness | Section 14 lists the rules that need new or changed requirements. **The requirements are protected and are not edited here.** |

## Major

| # | Finding | Disposition |
| --- | --- | --- |
| M1 | Dev mode on loopback is still reachable from a browser (DNS rebinding, cross-site requests). | Section 6, new safeguards 9 and 10: `Host` and `Origin` checks; loopback IPs only; a real `dev` user row; keys ignored. |
| M2 | MCP does not follow the OAuth discovery model; no `Origin` validation; authorization might be cached per session; token audience shared with REST. | Section 7: v1 uses API keys, discovery **deferred** with the reason; `Origin` validation; authorization on every request; separate `mcp_audience`. |
| M3 | Key failures counted per key `id` allow lock-out of a pipeline by anyone who knows the public id; unknown ids leak by timing. | Section 5: limits per source address; identical 401; dummy hash. |
| M4 | JWT handling thinner than ADR 0003: JWKS refresh and outage behavior, algorithm from the JWKS key, maximum lifetime, access tokens only. | Section 4. |
| M5 | Identity key `(tenant, sub)` would merge users if a second provider is added. | `(tenant, issuer, sub)`. |
| M6 | A06 says "short expiry" but 365 days is allowed; A07 and A09 and A10 rows incomplete; rate limits only for keys. | Section 9 rows rewritten. |
| M7 | `Authorization: Bearer` versus `X-API-Key`: precedence and the `trsk_` prefix rule were not defined; both together should be rejected. | Section 5: both together are 400. |
| M8 | MCP error mapping, `idempotencyKey` scope, and size limits without numbers. | Section 7: numbers and scope given as defaults. |
| M9 | Scope: JWT, keys, dev mode and 35 MCP tools approved as one unit. | Header "Phasing": three parts in order, MCP read tools first. |
| M10 | Pipeline keys carry full `user` rights, although a CI job needs a few operations only. | **Not applied.** A `ci` key type (record events, put versions, upload SBOMs, add dependencies) changes behavior and the contract. **Decision for a person.** |

## Nits (applied unless noted)

Section 3 sentence about key metadata split; audit source `apiKey` versus `ci` aligned to the contract; section 8 says the contract changes are already in `api/openapi.yaml`; warning interval fixed at 60 seconds; terms linked to the requirements; rate limits behind a gateway rely on the trusted gateway setting (ADR 0013, not repeated here); the tool table duplicates the REST operations (**kept**, generating it from OpenAPI is a T8b task); why dev mode if a Keycloak compose stack exists (**kept**, ADR 0008 decided it for startup time and tests).

## Answers to the open questions (proposals)

See design section 12. Questions 1 to 5 have a recommended answer. **Question 6 (claim names and the identity provider) needs an answer from the person who runs the provider**; the defaults keep v1 working with the Keycloak and Auth0 examples (T1.19).

## What a person must decide before approving

1. Accept the 30-day staleness bound for keys (B1), or require a provider lookup.
2. The `SECURITY DEFINER` key lookup (B4).
3. A `ci` key type or full `user` keys (M10).
4. The proposed answers 1 to 5 and the provider for answer 6.
5. Approve the new and changed requirements of design section 14 (they are written after approval, test-first).
