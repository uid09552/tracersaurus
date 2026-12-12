# API guidelines

Applies to every HTTP API. Changing the API spec requires human approval (guardrail G1). Changing this file does too.

## Source of truth

* The OpenAPI 3.1 file in `api/openapi.yaml` is the contract. Code and the generated Angular client follow it. The build fails if they drift.
* Design the spec first, get it approved, then implement.

## Resources and paths

* Base path `/api/v1`. A breaking change means a new major version path. Never break `v1` clients in place.
* Plural nouns, lowercase, kebab-case: `/projects/{projectId}/releases`.
* Tenant never appears in the path or in a parameter. It comes from the validated token (see [security.md](security.md)).
* IDs are opaque strings (UUID). Clients must not parse them.
* Release versions are strings. Ordering rules are defined in the glossary, not by string compare.

## Methods and status codes

| Use | Method | Success |
| --- | --- | --- |
| Read one or list | GET | 200 |
| Create | POST | 201 with `Location` |
| Replace or amend | PUT / PATCH | 200 |
| Delete | DELETE | 204 |
| Accepted for async work (SBOM parse) | POST | 202 with a status resource |

* GET is safe and has no side effects.
* Writes from CI are idempotent: the same request twice gives the same result. Use a natural key (project, release version, stage) or an `Idempotency-Key` header. The same key with different content returns 409.
* Use 401 for missing or invalid credentials, 403 for a valid user who may not do this, 404 for a resource that does not exist **or belongs to another tenant**, 409 for conflicts, 422 for valid JSON that breaks a rule, 429 with `Retry-After` for rate limits.

## Errors

* Use RFC 9457 problem details (`application/problem+json`): `type`, `title`, `status`, `detail`, plus `traceId`.
* Errors name what is valid (for example the allowed stage names). They never include stack traces, SQL, internal hostnames or another tenant's data.
* Validation errors list every field problem in one response.

## Collections

* Cursor pagination: `?limit=` (default 50, max 200) and `?cursor=`. Responses carry `nextCursor`.
* Sorting: `?sort=field` or `?sort=-field`, only on documented fields.
* Filtering: named query parameters, documented per endpoint. No free-form query language.
* Every list has a stable default order.

## Data

* JSON, `camelCase` fields. Dates are RFC 3339 UTC timestamps. Planned dates that have no time are plain `YYYY-MM-DD`.
* Enums are closed lists in the spec. Adding a value is a spec change that needs approval.
* No `null` for "not set": omit the field. Document the exceptions.
* Request bodies reject unknown fields.
* Size limits are in the spec: SBOM upload maximum, page size, graph depth and node caps. Graph responses carry a `truncated` flag.

## Compatibility

* Adding an optional response field is compatible. Anything else (removing or renaming a field, changing a type, tightening validation, adding a required request field) is breaking.
* CI runs a breaking-change detector against the base branch. A breaking change needs a new version path and approval.

## Documentation

* Every operation has `operationId`, a summary, all status codes it can return, and an example.
* Every operation lists the roles allowed to call it.
* Lint with Spectral in CI.

## Implementation rules

These come from the architecture guardrails ([architecture.md](architecture.md)).

* **Contract and code stay equal.** `api/openapi.yaml` is the approved contract. The spec generated from the code (utoipa) must equal it. CI fails on any difference, so an agent cannot change the API by changing code.
* **Thin handlers.** Extract, validate, call one application use case, map the result. No business rules or Diesel in handlers.
* **Separate types.** HTTP DTOs are not domain entities and not Diesel models.
* **Validate at the edge** with `garde`, then build domain newtypes. Validation never decides authorization.
* **Central auth.** Authentication and authorization run in middleware or extractors. Role and tenant are checked on the server for every request.
* **Limits.** Body size, connection, timeout and concurrency limits are set in one middleware stack. Graceful shutdown drains in-flight requests.
* **No blocking** on async threads. No `unwrap()` or `expect()` on request data.
* **Stable error codes.** Internal errors map to documented problem `type` values. SQL and internal details never reach clients.
* **Pagination is mandatory** on every collection. No unbounded reads.
