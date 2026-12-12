# API guidelines

Applies to every HTTP API. Changing the API spec or this file needs human approval (G1).

## Contract

* `api/openapi.yaml` (OpenAPI 3.1) is the contract. Design it first, get it approved, then implement. The spec generated from the code (utoipa) MUST equal it; CI fails on any difference, so code cannot change the API. The Angular client is generated from it. Operational endpoints (`/healthz`, `/readyz`) and `/mcp` are outside it; MCP tools are in `api/mcp-tools.json`.
* Every operation has `operationId`, summary, every status code it can return, an example and `x-roles`. Lint with Spectral.

## Paths and methods

* Base path `/api/v1`. A breaking change means a new major path; never break `v1` in place. Plural, lowercase, kebab-case nouns.
* The tenant never appears in a path or parameter; it comes from the token (see [security.md](security.md)). IDs are opaque UUIDs. Versions are strings with documented ordering, never string compare.
* GET is safe. POST creates (201, `Location`) or accepts async work (202 with a status resource). PUT and PATCH change (200). DELETE returns 204.
* CI writes are idempotent: a natural key (project, version, stage) or `Idempotency-Key`. Same key with different content returns 409.
* 401 missing or invalid credentials. 403 role not allowed. 404 not found **or another tenant's**. 409 conflict. 422 valid JSON breaking a rule. 429 with `Retry-After`.

## Errors

RFC 9457 `application/problem+json` with `type`, `title`, `status`, `detail` and `traceId`. Errors name valid values (for example allowed stage names) and list every field problem at once. Internal errors map to documented `type` values. They never carry stack traces, SQL, hostnames or another tenant's data.

## Collections

Cursor pagination (`limit` default 50, max 200; `cursor`; `nextCursor`) is mandatory on every collection. `sort=field` or `sort=-field` on documented fields only. Named filter parameters, no free-form query language. Stable default order.

## Data

* `camelCase` JSON. Timestamps RFC 3339 UTC; plain `YYYY-MM-DD` for planned dates. Omit unset fields instead of `null`.
* Enums are closed; adding a value is a spec change. Request bodies reject unknown fields.
* Limits are in the spec: SBOM size and components, page size, graph depth and nodes. Graph responses carry `truncated`.
* Concurrent edits use `ETag` and `If-Match` once the spec has them (task T0.6a).

## Compatibility

Adding an optional response field is compatible. Anything else (remove, rename, retype, tighten validation, add a required request field) is breaking. CI runs a breaking-change detector (`oasdiff`) against the base branch; a breaking change needs a new version path and approval.

## Implementation

Handlers are thin: extract, validate with `garde`, call one use case, map the result. DTOs, domain entities and Diesel models are separate types. Authentication, the role check and the tenant wrapper are central, never per handler. Body, connection, time and concurrency limits sit in one middleware stack; shutdown drains in-flight requests. No blocking work on async threads, no `unwrap` or `expect` on request data. See [architecture.md](architecture.md).
