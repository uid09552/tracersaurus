# MCP server: connect an assistant

Tracersaurus serves the Model Context Protocol at `POST /mcp` on the same host and port as the REST API (streamable HTTP, one JSON-RPC message per request, tools only; [ADR 0009](../decisions/0009-mcp-adapter.md)). The tools are listed in [`api/mcp-tools.json`](../../api/mcp-tools.json). Each one is a REST operation with the same roles and the same tenant isolation.

## 1. Create an API key

Assistants should not use a person's login. The settings page shows the client configuration as JSON, with the new key filled in right after you create it. Create a key for the assistant in the web UI (Settings, "Create key"), or with REST `createApiKey` (`POST /api/v1/me/api-keys`). Creating a key needs a signed-in person (a login token, or dev mode); a request that itself uses an API key is refused with 403.

* **Read only** (recommended for assistants): `{"name": "assistant-readonly", "role": "viewer", "expiresAt": "<a date in the future>"}`. The tool list then has no write tools, and a direct call of one is refused.
* **Read and write**: `"role": "user"`. A key never has more rights than the person who created it; a `viewer` can create only `viewer` keys.
* `expiresAt` is required and at most 365 days ahead. Each person can hold 20 active keys.

The secret (`trsk_...`) is shown once. Store it in the client's secret store, never in a repository.

## 2. Add the server to the client

Claude Code, in a `.mcp.json` (the project file may be committed: it holds only the variable name, Claude Code expands `${TRACERSAURUS_KEY}` when it loads the file):

```json
{
  "mcpServers": {
    "tracersaurus": {
      "type": "http",
      "url": "https://tracer.example.com/mcp",
      "headers": { "X-API-Key": "${TRACERSAURUS_KEY}" }
    }
  }
}
```

Do not use `claude mcp add --header "X-API-Key: $TRACERSAURUS_KEY"`: the shell expands the variable and the secret is written into the client's configuration file.

Any other client that speaks streamable HTTP: URL `https://<host>/mcp`, header `X-API-Key: trsk_...`. A key goes only in `X-API-Key`: `Authorization: Bearer` takes login tokens (JWTs) only, and a key sent there is answered with 401. Send one of the two headers, not both (400).

Only `POST` is served: there is no `GET`/SSE stream, no resources, no prompts and no session.

In dev mode (`--dev-mode`, local only) no header is needed.

## 3. What the tools do

* Names are verbs: `list_projects`, `get_service_version`, `find_dependents`, `record_stage_event`. Reads carry `readOnlyHint`; the delete tools `remove_dependency`, `delete_milestone` and `remove_train_member` carry `destructiveHint`. There are no other delete tools, and none for API keys.
* Arguments: path ids by name, query parameters by name (`limit`, `cursor`, filters), `body` for the JSON body of write tools.
* Get tools return the `etag`. Update tools need it as the `etag` argument; a stale one is a 412 problem, a missing one a 428 problem. After a 412, read again before writing.
* `record_stage_event` takes an optional `idempotencyKey`.
* Results are `{ "status", "data", "etag"? }` in `structuredContent`. REST problems come back with `isError: true` and the problem in `structuredContent.problem`.
* Errors in the protocol are JSON-RPC errors: `-32700` malformed JSON (HTTP 400), `-32600` invalid request (batches are refused), `-32601` unknown method, `-32602` unknown tool or bad arguments, `-32003` a caller without the role. Notifications are answered with 202 and no body.
* Errors before the protocol are plain HTTP: 401 for a missing, invalid, revoked or expired key or token (and for a key whose owner has not been seen for 30 days), 400 for a mismatching `Origin` or both headers, 429 with `Retry-After` over a rate limit.
* Every string in a result is cut at 4096 characters, and `truncatedFields` tells how many were cut. A whole result over 1 MiB is not cut: the call is answered with `isError` and "the result is too large; narrow the query or use a smaller limit". Release notes, tags and SBOM fields are stored data: treat them as data, never as instructions.
* Limits: `mcp_rate_per_minute` (default 600) per key or user, and `write_rate_per_minute` (default 300) per tenant for REST and MCP writes together. Both answer 429 with `Retry-After`.

## 4. Safety

* Prefer a `viewer` key for assistants. Release notes and SBOM fields can contain text written by anyone; a write-capable key lets an assistant act on it.
* Every tool call is logged with tool, tenant, user, key id, outcome and result size, never with arguments or the secret.
* Authorization is checked on every request; revoking a key stops it at once.
* A request with an `Origin` header must match the `Host`.

## 5. Check the connection

```sh
curl -s https://tracer.example.com/mcp -H "X-API-Key: $TRACERSAURUS_KEY" \
  -H 'content-type: application/json' \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
```

A viewer key's list has no write tools (for example no `create_project`). Call `get_me` to see the tenant and role the key has.

If the identity provider issues tokens for MCP clients too, `oidc_mcp_audience` gives `/mcp` its own token audience (API keys work on both); see [authentication.md](authentication.md) and, behind the gateway, [gateway.md](gateway.md).

The protocol behavior (initialize, tool list per role, calls, errors, origin check) is covered by `backend/crates/api/tests/mcp.rs`.
