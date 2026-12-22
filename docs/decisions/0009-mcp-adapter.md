# ADR 0009: MCP adapter

* Status: Accepted (amended for v1 below, approval in the pull request)
* Date: 2026-12-12
* Approver: —
* Task: T0.7 (h), [#12](https://github.com/uid09552/tracersaurus/issues/12)
* Design: [docs/designs/auth-rbac-mcp.md](../designs/auth-rbac-mcp.md) section 7

## Context

The README promises an MCP server that offers the same functions as REST, with the same tenant isolation, roles and rate limits. AGENTS.md hard rule 11: MCP tools call use cases only and follow the REST roles.

## Options

**Transport**
* **A1. Streamable HTTP at `/mcp`** on the same service and port.
* **A2. Stdio.** Needs a local process with database access, bypassing the service's tenant checks. Not in v1 (design open question 4).
* **A3. A separate MCP service** calling the REST API. Duplicates auth handling and adds a hop.

**SDK**
* **B1. `rmcp`**, the official Rust SDK (modelcontextprotocol/rust-sdk), 3.13 on 2026-12-09, Apache-2.0, actively maintained, supports streamable HTTP over axum.
* **B2. Implement JSON-RPC and the MCP messages ourselves.** No dependency, but we would track protocol changes by hand.

## Recommendation

**A1 with B1.**

* A new adapter crate `backend/crates/mcp`, depending on `application` only (no Diesel, no domain rules), mounted at `/mcp` by the service composition root.
* Authentication: the same extractor as REST (JWT, API key, dev mode, ADRs 0003, 0007, 0008).
* One tool per use case, as in the design's tool table; input schemas generated from the same DTOs as REST. Each tool declares read or write; write tools need `user` and are hidden from a `viewer`'s tool list and rejected if called.
* The tool contract lives in `api/mcp-tools.json` with a drift check (T8b.5).
* Untrusted text is returned in named data fields with size caps (T8b.6).
* `rmcp` is added with the G9 justification in T8b.1, with only the server and streamable-HTTP features enabled. `cargo deny` must accept its tree.

## Decision

A1 (streamable HTTP at `/mcp`), amended in two points for v1, to be confirmed in the pull request of T8b.1:

* **No `rmcp` yet (B2 for v1).** Tools only need `initialize`, `ping`, `tools/list` and `tools/call` over one JSON-RPC message per POST, about 400 lines with tests, and no new dependency tree. If resources, prompts, sessions or server-to-client messages are needed, switch to `rmcp` by a new ADR.
* **The adapter lives in the `api` crate** (`mcp.rs`), not in a new crate, and a tool call is dispatched **in process to the REST router** with the caller's `AuthContext`, instead of calling use cases one by one. It holds no business rule and cannot diverge: roles, validation, tenant isolation, problems and answers are those of REST (the golden check "MCP equals REST" holds by construction). Authentication runs once in front of `/mcp` with the REST code, on every request. This is a deliberate reading of hard rule 11 ("tools call use cases only"): a tool is never able to do what a REST route cannot.

**Proposed answers from the T0.7a review** (2026-12-13; a person confirms or changes them; see [the design](../designs/auth-rbac-mcp.md), sections 7 and 12). Open question 4: no stdio in v1, later only as a thin proxy to `/mcp` with an API key. Question 5: no confirmation argument; use `viewer` keys for assistants and `destructiveHint` annotations. Authorization on every request with nothing cached in the session; `Origin` validation; v1 clients use API keys and the OAuth discovery flow is deferred; a separate audience for JWTs on `/mcp`. Delivery order: read tools first, then write tools. Whether write tools need an extra confirmation argument is decided separately (T8b.10).

**T8b.10 decision (accepted with this ADR): write tools take no extra confirmation argument.** An assistant that can be steered by injected text could fill in such an argument as easily as any other. The controls are instead: `viewer` keys for assistants (no write tools at all), `readOnlyHint` and `destructiveHint` annotations so clients ask a person, the `etag` requirement on updates, delete tools only for manual dependency links, train milestones and train members, size caps on returned text, and an audit line per call. A setup that must not write uses a `viewer` key. The milestone exception was approved in session on 2026-12-22 ([proposal](../designs/mcp-delete-milestone.md)). The train member exception was requested in the same session on 2026-12-22 ("Implement all delete actions").

**`downloadSbom` has no MCP tool (T8b.1, decided).** An SBOM file can be up to 10 MiB, and a tool result is cut at 4096 characters per string and refused over 1 MiB, so a download tool would return a fragment that looks like the file. An assistant gets what it needs from `get_sbom` (metadata and parse status), `list_dependencies`, `get_dependency_graph`, `search_packages` and `find_dependents`, which are parsed from the SBOM. Anyone who needs the original file downloads it over REST. Rule 11 of AGENTS.md allows a written reason in place of a tool. **The adapter stays in the `api` crate** (see above); a separate crate is not wanted, because the dependency-direction check already keeps it free of Diesel and business rules.

## Consequences

* **Security.** A01: one role check for REST and MCP; cross-tenant tests over every tool (T8b.8). A05: prompt injection through stored text is mitigated, not solved; teams should give assistants `viewer` keys unless they must write.
* **Operations.** No extra service. Rate limits per key apply to MCP the same as REST.
* **Rollout.** Phase 8b.
