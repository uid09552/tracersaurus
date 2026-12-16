# Shared HTTP layer

Every endpoint gets the same error shape, paging, request limits and rate limiting from the `tracersaurus-api` crate. Handlers pick a kind of error; they never build responses by hand.

## Errors

All errors are RFC 9457 `application/problem+json`:

```json
{
  "type": "https://tracersaurus.dev/problems/validation",
  "title": "Validation failed",
  "status": 400,
  "detail": "the request has invalid fields",
  "traceId": "3f6c1d0a9b7e4c25a1d8e0f4b2c93a67",
  "errors": [{ "pointer": "/name", "message": "length is lower than 1" }],
  "allowed": ["name", "-name"]
}
```

* `type` is stable per kind (`bad-request`, `validation`, `unauthorized`, `forbidden`, `not-found`, `method-not-allowed`, `conflict`, `precondition-failed`, `precondition-required`, `payload-too-large`, `unsupported-media-type`, `unprocessable`, `timeout`, `rate-limited`, `overloaded`, `internal`). The URI is an identifier; nothing is served there.
* `traceId` equals the `X-Request-Id` response header. A caller's `X-Request-Id` is reused if it is at most 64 characters of `A-Za-z0-9-_.`; otherwise a new id is made.
* `errors` lists every field problem at once (`pointer` is a JSON Pointer, or `#/query/<name>`). `allowed` names the valid values when a value was not allowed.
* Responses that a layer produced without a body (unknown route, wrong method, body too large, timeout, a panic) are turned into the same shape. A panic or a 500 never carries the cause: no SQL, paths or messages.

400 is a malformed or invalid request (including unknown fields and failed validation), 422 is valid JSON that breaks a domain rule.

## Collections

`QuerySpec` declares what an endpoint accepts, once, as a constant:

```rust
const SPEC: QuerySpec = QuerySpec {
    sorts: &["name", "createdAt"],
    default_sort: "name",
    filters: &[("tag", true), ("state", false)], // (name, repeatable)
};
let query = SPEC.parse(&uri)?; // limit, cursor, sort, filters
```

* `limit` is 1 to 200 (default 50). `sort=field` or `sort=-field` on listed fields only. Unknown or repeated parameters are 400s that name the parameter.
* Fetch `limit + 1` rows and call `Page::from_rows`: the response is `{ "items": [...], "nextCursor": "..." }`, and `nextCursor` is absent on the last page.
* A `Cursor` holds the sort key values of the last row, encoded as unpadded URL-safe base64 (at most 512 characters). It is opaque and not a credential: tenant isolation comes from row-level security, so a forged cursor can only move within the caller's own data. A cursor that does not decode is a 400.

## Request bodies

`ValidJson<T>` needs `Content-Type: application/json` (415 otherwise), rejects unknown fields (put `#[serde(deny_unknown_fields)]` on `T`), validates with `garde` and returns every problem at once. Field names in pointers are camelCase.

## Limits

| Limit | Setting | Answer |
| --- | --- | --- |
| Body size | `max_body_bytes` | 413 |
| Request time | `request_timeout_secs` | 408 |
| Requests in flight | `max_concurrent_requests` | 503 with `Retry-After` |
| Requests per minute per source address | `rate_limit_per_minute` | 429 with `Retry-After` |
| Writes per minute per tenant | `write_rate_per_minute` | 429 with `Retry-After`; reads are not counted |
| MCP calls per minute per API key or user | `mcp_rate_per_minute` | 429 with `Retry-After`; REST calls are not counted |

`/healthz` and `/readyz` are exempt from the concurrency and rate limits. The rate limit keys on the TCP peer; `X-Forwarded-For` is never trusted. Behind a gateway every request shares the gateway's address, so the gateway should also limit per client; per-principal limits arrive with authentication (T1.5).

On SIGTERM the server stops accepting connections and gives in-flight requests `shutdown_grace_secs` to finish, then closes them.
