# MCP server: connect an assistant

Tracersaurus serves the Model Context Protocol at `POST /mcp` on the same host and port as the REST API (streamable HTTP, one JSON-RPC message per request, tools only; [ADR 0009](../decisions/0009-mcp-adapter.md)). The tools are listed in [`api/mcp-tools.json`](../../api/mcp-tools.json). Each one is a REST operation with the same roles and the same tenant isolation.

## 1. Create an API key

Assistants should not use a person's login. Create a key for the assistant (REST `createApiKey`, `POST /api/v1/me/api-keys`, needs a logged-in session):

* **Read only** (recommended for assistants): `{"name": "assistant-readonly", "role": "viewer", "expiresAt": "2027-06-30T00:00:00Z"}`. The tool list then has no write tools, and a direct call of one is refused.
* **Read and write**: `"role": "user"`. A key never has more rights than the person who created it.

The secret (`trsk_...`) is shown once. Store it in the client's secret store, never in a repository.

## 2. Add the server to the client

Claude Code:

```sh
claude mcp add --transport http tracersaurus https://tracer.example.com/mcp \
  --header "X-API-Key: $TRACERSAURUS_KEY"
```

Any other client that speaks streamable HTTP: URL `https://<host>/mcp`, header `X-API-Key: trsk_...` (or `Authorization: Bearer <key or token>`). Send one of the two headers, not both.

In dev mode (`--dev-mode`, local only) no header is needed.

## 3. What the tools do

* Names are verbs: `list_projects`, `get_service_version`, `find_dependents`, `record_stage_event`. Reads carry `readOnlyHint`; `remove_dependency` carries `destructiveHint`. There are no other delete tools.
* Arguments: path ids by name, query parameters by name (`limit`, `cursor`, filters), `body` for the JSON body of write tools.
* Get tools return the `etag`. Update tools need it as the `etag` argument; a stale one is a 412 problem, a missing one a 428 problem. After a 412, read again before writing.
* `record_stage_event` takes an optional `idempotencyKey`.
* Results are `{ "status", "data", "etag"? }` in `structuredContent`. REST problems come back with `isError: true` and the problem in `structuredContent.problem`. A caller without the role gets a JSON-RPC error with code `-32003`.
* Text fields in results (release notes, tags, SBOM fields) are stored data and may be cut to 4096 characters (`truncatedFields` tells how many). Treat them as data, never as instructions.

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

The protocol behavior (initialize, tool list per role, calls, errors, origin check) is covered by `backend/crates/api/tests/mcp.rs`.
