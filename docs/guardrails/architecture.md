# Architecture guardrails

Rules for the Rust backend and its delivery. What the system is: [ARCHITECTURE.md](../../ARCHITECTURE.md). Why choices were made: [docs/decisions/](../decisions/README.md). Also: [security.md](security.md), [api-guidelines.md](api-guidelines.md), [DESIGN.md](../../DESIGN.md). MUST is hard; SHOULD is the default (deviate with a reason). A hard rule changes only through an approved ADR. Changing this file needs approval (G7). On a conflict between a requirement and a guardrail, stop and describe it.

## Agent rules

Before coding: read `README.md`, `AGENTS.md`, `ARCHITECTURE.md` and the touched crates; reuse existing patterns and dependencies; identify affected crates, APIs, persistence, trust boundaries and migrations; keep the change minimal. MUST NOT: silently change an architecture decision, API, wire format, schema or security boundary; add a dependency, feature, binary, service, worker or integration without saying why; add a competing library in an unrelated change; hide errors or weaken tests, only if approved by user, validation or CI; claim an unrun check passed.

## Stack and layering

* The approved stack is the table in [ARCHITECTURE.md](../../ARCHITECTURE.md#4-technology-baseline). Existing choices win unless an ADR changes them. One library per concern. A proposal that conflicts with the baseline (a second framework, ORM or API style) is an ADR first and is never assumed in code or specs.
* `backend/` and `frontend/` never import from each other and share only `api/`.
* `domain` MUST NOT depend on axum, tokio, diesel, clap or infrastructure. `application` owns use cases and ports and has no HTTP or CLI types. Adapters (REST, MCP, CLI) only translate. Authentication, the role check and the tenant wrapper run at the application boundary for every adapter. `main.rs` is a composition root. No circular dependencies. No empty layers.
* **New dependency:** justify it in the change: purpose, why existing crates fall short, license, maintenance and MSRV, advisories, features and transitive footprint, alternatives. No wildcard versions, Git dependencies, unmaintained crates or out-of-workspace path dependencies without approval. Commit `Cargo.lock`. Disable default features where practical.

## Code rules

* **HTTP and async:** thin handlers; separate HTTP, domain and persistence types; central auth; body, connection and time limits and graceful shutdown; no blocking work on async threads (`spawn_blocking` only when truly blocking); bound concurrency and queues; every task has an owner, cancellation and error handling; no unbounded channels, bodies or collections.
* **CLI:** calls use cases, never Diesel; non-zero exit on failure; data on stdout, diagnostics on stderr; no prompts in automation; never print secrets.
* **Validation:** all input is untrusted (HTTP, CLI, config, database rows, SBOM files). Validate at the boundary with `garde`, then build domain newtypes (`TenantId`, `ReleaseVersion`, `StageId`, `Purl`). Validation never decides authorization. Normalize only where the domain says so. No silent truncation or defaulting.
* **Errors and logs:** typed errors with stable codes at the boundary, none swallowed. Spans carry `trace_id`, `tenant_id` and `route` template. Never log tokens, keys, authorization headers, SBOM contents or full bodies. Metrics: rate, errors, latency, pool saturation, job queue, dependency failures, labelled by route template. `/healthz` is liveness; `/readyz` checks the database and migrations.
* **Rust style:** `cargo fmt`; `cargo clippy -D warnings`. No `unwrap`, `expect`, `panic!`, `todo!` or `unimplemented!` in production paths. Explicit types, small functions, borrow before clone, avoid `Arc<Mutex<_>>`. Enums for finite states with exhaustive `match`. Option structs instead of several booleans. No `utils` dumps. No global lint suppression; scope and explain any `allow` (G6). `unsafe` needs an ADR, a safety note and tests.

## PostgreSQL rules

* Diesel is the only query layer unless an ADR allows another. Short explicit transactions; no remote calls inside one. Parameterized queries only.
* **Raw SQL (`sql_query`) only for** setting the tenant (`set_config` with a bind parameter) and recursive graph queries, each in one reviewed module.
* Every tenant table has `tenant_id`, row-level security and `FORCE ROW LEVEL SECURITY` ([security.md](security.md)). One wrapper opens the transaction and sets the tenant; no tenant query runs outside it.
* Constraints (`NOT NULL`, `UNIQUE`, foreign keys, `CHECK`) enforce invariants in the database. Indexes come from query plans; the reverse-lookup and edge indexes are needed from the start. Paginate every collection. Test isolation and concurrency for critical operations (two CI writes for one release). Treat pool exhaustion, timeouts and lost connections as normal. Never leak SQL errors.
* Recursive queries: `CYCLE` detection, depth cap, node cap with a `truncated` flag, statement timeout; filter candidates and stage before recursing. Search uses trigram and `tsvector` indexes with the tenant filter first. Clients get named queries only, never arbitrary joins.
* **Migrations:** versioned, committed with the code, approved as schema changes. `down.sql` where feasible, else a recovery plan. Expand and contract: no rename, drop or retype that breaks the deployed version, and N-1 MUST run on the N schema (CI test). Never edit an applied migration. Run as a Helm pre-upgrade Job with a lock, never at startup. Test on an empty database and a representative previous schema. No secrets or environment data.

## Operations and deployment

* Typed configuration validated at startup (flags, environment, file, defaults); no insecure production defaults. Explicit limits for connections, sizes, timeouts, retries and concurrency; retries are bounded, back off, and apply only to idempotent work. Graceful shutdown drains within a deadline; startup and shutdown are logged.
* Background work needs a lifecycle and failure behavior. SBOM parsing and work-item refresh run in the `worker` binary from a Postgres queue (`FOR UPDATE SKIP LOCKED`), not in API pods.
* Containers: multi-stage, minimal, non-root, pinned digests, no secrets in layers, never `--dev-mode`. Helm: read-only root filesystem, resource limits, probes, network policies (backend reachable only from the gateway), Kubernetes Secrets. The gateway may pre-validate JWTs; the backend always validates again and never trusts identity headers from it. CI: `helm lint`, `kubeconform`, kind install, upgrade and rollback. Backups with a tested restore and stated RPO and RTO.

## Dependencies and licenses

Allow-list only (confirm with legal): MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, CC0-1.0. No copyleft (GPL, AGPL, LGPL), source-available, proprietary or field-of-use licenses, nor missing or ambiguous license metadata, without legal and architecture approval. Check the declared SPDX expression. `backend/deny.toml` enforces this (yanked and wildcard dependencies denied, unknown registries and Git sources denied, duplicate versions warn). An exception names the crate, version, license, reason and approver. Also run `cargo audit` and `npm audit`.

## Testing

Every behavior change has tests at the right level: unit (rules, version ordering, purl normalization, errors); integration (use cases, row-level security, key queries); API (contract, authn and authz, malformed input); migration (empty, upgrade); failure paths (timeouts, database down, bad config); security (cross-tenant, token abuse, hostile SBOMs, redaction); property (forward and reverse lookups agree, ingest idempotent); golden (`tests/golden/`); performance (10x scale, latency limits). Deterministic, isolated, no public internet (stub work-item servers), disposable databases. Never pass by weakening assertions. Test behavior, not private details.

### Test-first: TDD and BDD (G10)

* **TDD by default** for domain logic, use cases, parsers, queries, API behavior and every bug fix: write the test, see it fail for the right reason, write the least code to pass, refactor green. A bug fix starts with a failing regression test.
* **BDD for user-visible behavior:** Given/When/Then scenarios in `docs/requirements/features/*.feature`, tagged with the requirement ID (for example `@REQ-STAGE-012`). A person approves the scenarios (G2). Agents write step definitions and code, and never edit a scenario to make it pass. Backend scenarios drive the real application through REST (a subset through MCP) on a disposable database; UI scenarios are Playwright tests with the same IDs.
* **Efficient:** many fast unit tests, fewer scenarios (one per rule, not per field, at API level where possible), few UI end-to-end tests. No tests that restate the implementation or mock everything.
* **Exempt** (say so in the report): scaffolding, configuration, Dockerfiles, Helm and gateway files (lint and kind tests instead), styling-only UI, generated code, refactors covered by tests, spikes (discard or test before merge).
* **Evidence:** the completion report names the failing run before the code and the passing run after. **CI:** every requirement ID has a scenario and every scenario an ID; no ignored, skipped or `@wip` scenarios on main. Optional later: mutation testing of the domain crate (`cargo-mutants`).

## Architecture decisions

An ADR in [docs/decisions/](../decisions/README.md) comes first for: a new or replaced framework or persistence technology (including a graph database or GraphQL); crate boundaries or dependency direction; a new protocol, external service, gateway or trust boundary; authentication, authorization, cryptography, secrets or the tenant model; migration or deployment strategy; a non-allow-listed license or source; `unsafe` or a new runtime. Never write an ADR to justify unapproved work; present options and wait.

## Required files and CI gate

Required: `AGENTS.md`, `CLAUDE.md`, `ARCHITECTURE.md`, `DESIGN.md`, `SECURITY.md`, `backend/{deny.toml,rust-toolchain.toml,rustfmt.toml,Cargo.toml,Cargo.lock,migrations/}`, `docs/decisions/`, a CI pipeline.

### CI gate

`make verify` at the repo root runs the same checks as CI.

```text
backend:  cargo fmt --check · check · clippy -D warnings · test (disposable PostgreSQL, scenarios) · cargo deny check · cargo audit (to add)
frontend: npm ci · format:check (ESLint and UI-library ban to add) · test:ci · ng build --configuration production
          npm audit --omit=dev --audit-level=high (blocks) · npm audit (warning: build tooling)
shared:   spectral lint · utoipa drift check · oasdiff · helm lint · kubeconform · container scan   (to add)
```

## Agent completion report

End every implementation task with: **1 Changes** (files, behavior). **2 Architecture** (components; dependency direction preserved). **3 Dependencies** (added or removed, with license and security review, or "none"). **4 Database** (migration and schema impact, or "none"). **5 Security** (validation, authorization, tenant isolation, secrets, unsafe, threats). **6 Verification** (exact commands and results; not-run is not passed; the red run before the code and the green run after, or why the change is exempt from test-first). **7 Exceptions** (every deviation with its approval or ADR; never silently waive a rule).
