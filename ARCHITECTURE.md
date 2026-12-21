# Architecture

What Tracersaurus is made of and how the parts fit. The rules for changing it are in [docs/guardrails/](docs/guardrails/README.md). Decisions and their reasons are in [docs/decisions/](docs/decisions/README.md). Feature designs are in [docs/designs/](docs/designs/). Product scope is in [README.md](README.md) and [concepts_brief.md](concepts_brief.md).

**Status:** implemented (many requirements and ADRs still await approval, see [docs/decisions/README.md](docs/decisions/README.md)): REST and MCP API, worker, tenants CLI, migrations, row-level security, the Angular UI, Docker, Compose, Helm and the gateway. Open items are tracked in [tasks.md](tasks.md). Sections that describe a target say so.

## 1. Overview

```text
 browser (Angular)      AI assistant (MCP)        pipeline (API key)
        \                     |                     /
         +------------- APISIX gateway ------------+     TLS, routing, rate limits, browser login, JWT pre-check
                              |
              backend service  (REST /api/v1, MCP /mcp)         worker (SBOM parsing, jobs)
                              \                                  /
                               +-------- PostgreSQL ------------+     row-level security per tenant
                    OIDC provider (Keycloak, Auth0, ...)  issues the JWTs
```

* One backend codebase produces one image with commands: `serve` (REST and MCP), `worker`, `migrate`, `tenant create`.
* PostgreSQL is the only datastore: normalized tables, search indexes, the dependency graph (recursive queries), a job queue, and raw SBOM files stored by hash.
* The UI is a static Angular app served by its own container, configured at start from environment variables.
* Authentication: OIDC JWTs for people, hashed API keys owned by people for pipelines and MCP clients, and a `--dev-mode` for local use only. Design: [docs/designs/auth-rbac-mcp.md](docs/designs/auth-rbac-mcp.md).

## 2. Layout

```text
backend/   Cargo workspace. Builds, tests and ships on its own.
           crates/{domain,application,infrastructure,api}/   apps/service/   migrations/
frontend/  Angular app with Siemens iX. Builds, tests and ships on its own.
api/       openapi.yaml (the REST contract), mcp-tools.json (the MCP tool contract)
deploy/    helm/, apisix/, compose/
docs/      decisions/ designs/ guardrails/ requirements/ guides/        tests/golden/
```

`backend/` and `frontend/` never import from each other. They share only `api/`: the Angular client is generated from `openapi.yaml`, and the backend is checked against it.

## 3. Backend layers

```text
 REST (api)   MCP (api)   CLI        adapters: translate input and output only
        \         |        /
         Application                 use cases and ports; authentication, role check, tenant wrapper
              |
           Domain                    entities and rules; no framework dependencies
              ^
        Infrastructure               database, SBOM parsers, work-item clients (implements ports)
```

Every adapter calls the same use cases, so REST, MCP and CLI cannot differ in rules or access checks. Graph and reverse-lookup queries sit behind ports, so their storage can change without changing callers.

## 4. Technology baseline

Existing choices win unless an ADR changes them. One library per concern.

| Concern | Choice | Note |
| --- | --- | --- |
| Toolchain | Stable Rust pinned in `rust-toolchain.toml` | No nightly. |
| Runtime, HTTP | `tokio`, `axum`, `tower`, `tower-http` | Timeouts, tracing, limits and CORS in one place. |
| CLI | `clap` (derive) | Parsing only. |
| Serialization | `serde`, `serde_json` | Explicit DTOs. |
| PostgreSQL | `diesel`, `diesel-async`, one pool (`bb8`), `diesel_migrations` | Open: [ADR 0011](docs/decisions/0011-persistence-library.md) (`sqlx`). |
| Validation, errors | `garde`, domain newtypes; `thiserror` (`anyhow` only in binaries) | |
| Config, logs | `config`; `tracing` with OTLP export | |
| IDs, time | `uuid`, `time` | UTC only. |
| OpenAPI | `utoipa`, checked against `api/openapi.yaml` | |
| SBOM, package URLs | A maintained CycloneDX and SPDX crate (ADR), `packageurl` | Verify version support first. |
| MCP | Own JSON-RPC adapter, no SDK ([ADR 0009](docs/decisions/0009-mcp-adapter.md)) | `POST /mcp` in the `api` crate. |
| JWT | `jsonwebtoken` or equivalent (ADR) | Asymmetric algorithms only. |
| Tests | Built-in harness, `cucumber` for BDD (ADR), Playwright for UI | |
| Dependency policy | `cargo-deny` | |
| UI | Angular, Siemens iX | [DESIGN.md](DESIGN.md). |
| Delivery | Docker, Helm, Kubernetes, Apache APISIX | [ADR 0013](docs/decisions/0013-gateway.md) accepted. |

## 5. Data, graph and search

* **Single source of truth:** normalized PostgreSQL tables for service versions, packages, dependency edges and stage events. Every view (graph, schedule, reverse lookup) is rebuildable from them. A release unit is a **service version**; its stage is derived from **stage events** ([api/openapi.yaml](api/openapi.yaml)).
* **Indexes in both directions** on the edge table (source and target), `tenant_id` first, so forward ("what does this contain") and backward ("what is affected") traversals both use an index. Further indexes come from query plans.
* **Search:** `pg_trgm` GIN indexes for names and package URLs; `tsvector` GIN for full text such as release notes. The tenant filter comes first. `pg_trgm` is a contrib extension: create it in a migration and confirm the managed Postgres allows it.
* **Traversal:** forward and backward multi-hop queries with `WITH RECURSIVE` and `CYCLE` detection (PostgreSQL 14+), in the database. Candidates are pre-filtered (tenant, stage, search) before recursing, and the stage filter runs inside the query. Caps: depth, node count with a `truncated` flag, statement timeout.
* **Named queries only** (`getDependencyGraph`, `listPackageDependents`, service-version dependents). Clients cannot pass arbitrary joins or depths beyond the caps. Nested lookups are batched, with no N+1.
* **No graph extension to start.** Plain `WITH RECURSIVE` needs nothing to maintain and keeps full ACID and MVCC behavior. If task T9.1 shows the latency limits cannot be met after tuning, compare by ADR:
  * **pgGraph**, a Rust (`pgrx`) extension that compiles the tables into a compressed graph for fast traversal. Cost: a custom extension in every environment, coupling to the Postgres version, row-level security to re-verify.
  * **Apache AGE**, openCypher inside Postgres. Cost: the `agtype` type, separate graph storage, weaker fit with row-level security. Not planned.

## 6. Runtime and deployment

* **Gateway:** Apache APISIX terminates TLS, routes `/` to the UI and `/api` and `/mcp` to the backend, rate limits, sets security headers, and pre-validates JWTs. It also runs the browser login as a confidential OIDC client (authorization code with PKCE, code exchanged in the back channel), keeps the session in an encrypted `HttpOnly` cookie, and forwards the session's access token to the backend; the UI holds no token ([ADR 0020](docs/decisions/0020-gateway-oidc-login.md)). The backend validates again and never trusts identity headers from the gateway. Requests with an `X-API-Key` header pass through to the backend, which validates the key.
* **Worker:** SBOM parsing runs in the `worker` command of the same binary from a Postgres job queue (`FOR UPDATE SKIP LOCKED`), never in API pods.
* **Containers and Helm:** minimal non-root images with pinned digests, read-only root filesystem, network policy allowing the backend only from the gateway, migrations as a pre-upgrade job, Kubernetes Secrets for credentials. `--dev-mode` is never present.
* **Local:** `make dev` for the fast loop; `make stack-up` for the full containerized stack with Keycloak.

## 7. Decisions

| Topic | Status | Where |
| --- | --- | --- |
| All decisions and their status | See the index | [docs/decisions/README.md](docs/decisions/README.md) |
| Roles, API keys, dev mode, MCP | Design | [docs/designs/auth-rbac-mcp.md](docs/designs/auth-rbac-mcp.md) |
