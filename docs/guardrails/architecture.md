# Architecture guardrails

System architecture, frameworks and engineering rules for the Rust backend. Applies to all crates, binaries, tests, build scripts, migrations, CI configuration and dependency changes. Product-specific rules for security, the API and the UI are in [security.md](security.md), [api-guidelines.md](api-guidelines.md) and [DESIGN.md](../../DESIGN.md).

**Rule language.** MUST and MUST NOT are hard constraints. SHOULD and SHOULD NOT are defaults; a deviation needs a stated reason. MAY is optional. A hard constraint changes only through a human-approved architecture decision record (ADR). Changing this file needs human approval (guardrail G7).

If a requirement conflicts with a guardrail, stop and describe the conflict. Do not guess which rule wins.

## 1. Agent operating rules

Before changing code, the agent MUST:

1. Read `README.md`, `AGENTS.md`, `ARCHITECTURE.md`, the workspace `Cargo.toml` and the documentation of the crates it touches (where these exist).
2. Inspect existing code and tests before proposing a new abstraction or dependency.
3. Reuse existing patterns and approved dependencies. One library per concern.
4. Identify affected crates, public APIs, persistence model, network boundaries, security impact and migration impact.
5. Keep the change minimal and scoped to the requested behavior.
6. Run the formatting, lint, test, migration and dependency checks before declaring the task done.

The agent MUST NOT:

* Silently change an architectural decision, public API contract, wire format, database schema or security boundary.
* Add a dependency, feature, binary, service, background worker or external integration without saying why.
* Replace a library or add a competing framework as part of an unrelated change.
* Hide errors, weaken validation, disable tests or loosen CI checks to get a change through.
* Claim a check passed unless it ran it.

## 2. Approved technology baseline

Existing repository choices win unless an approved ADR changes them.

| Concern | Approved default | Rule |
| --- | --- | --- |
| Toolchain | Stable Rust, pinned in `rust-toolchain.toml` | No nightly without approval. |
| Async runtime | `tokio` | One runtime. Do not mix. |
| HTTP server | `axum` | Tower middleware and typed extractors. Thin handlers. |
| HTTP middleware | `tower`, `tower-http` | Timeouts, tracing, request limits and CORS in one place. |
| CLI (admin, migrations, tooling) | `clap` with derive | Parse in the CLI layer. No business logic in command handlers. |
| Serialization | `serde`, `serde_json` | Explicit API DTOs. Never serialize persistence models directly. |
| PostgreSQL | `diesel` + `diesel-async` | Query DSL by default. Raw SQL only in the cases listed in section 6. |
| Connection pool | One `diesel-async` pool integration (for example `bb8`) | Bounded size and timeouts. |
| Migrations | `diesel_migrations` | Versioned and committed. Never change production schema by hand. |
| Input validation | `garde` at the boundary, domain newtypes for invariants | Validate untrusted input before business logic. |
| Errors | `thiserror` | Typed errors in libraries and domain. Map at the boundary. |
| Process-level context | `anyhow` only in binaries | Never expose `anyhow::Error` from a reusable library API. |
| Configuration | `config` or the existing configuration layer | Typed, explicit defaults, fail fast. |
| Logging and tracing | `tracing`, `tracing-subscriber`, OTLP export | Structured logs. No secrets. |
| IDs | `uuid` | Domain or application services own ID creation, not handlers. |
| Time | `time` (or the existing crate) | UTC internally. No naive timestamps. |
| OpenAPI | `utoipa`, checked against the approved `api/openapi.yaml` | See [api-guidelines.md](api-guidelines.md). |
| SBOM parsing | A maintained CycloneDX and SPDX crate, chosen by ADR | Verify version support first. Do not assume full support. |
| Package URLs | `packageurl` | Normalized purl is the SBOM component key. |
| Tests | Built-in harness, `rstest` only where it clearly helps | Focused unit and integration tests. |
| Dependency policy | `cargo-deny` | Licenses, advisories, sources, duplicates in CI. |
| UI | Angular with Angular Material | See [DESIGN.md](../../DESIGN.md). |
| Packaging | Docker images, Helm chart, Kubernetes | See section 9. |

### Dependency selection

* Prefer mature, maintained crates with clear ownership, documentation and a compatible license.
* Check maintenance status, recent releases, Rust version requirements, transitive footprint and known advisories.
* Prefer fewer dependencies over convenience wrappers.
* No wildcard (`*`) versions. No Git dependencies, unmaintained crates or path dependencies outside the workspace without approval.
* Use compatible version requirements. Commit `Cargo.lock` for deployable binaries.
* Disable default features where practical and enable only what is needed.
* Every new direct dependency MUST be justified in the change description and reviewed for license and security impact. Report: name and purpose, why existing crates do not suffice, license expression, maintenance and MSRV, known advisories, enabled features and notable transitive crates, alternatives considered.

## 3. Workspace and layout

Separate domain logic, application use cases, adapters and entry points. Adapt names to the repository. Do not create empty layers. A small service MAY use modules in one crate instead of several crates.

```text
.
├── backend/                   # Rust workspace. Builds and tests on its own.
│   ├── Cargo.toml             # workspace and shared dependency policy
│   ├── Cargo.lock             # committed (binaries)
│   ├── rust-toolchain.toml
│   ├── rustfmt.toml  clippy.toml
│   ├── deny.toml              # licenses, advisories, bans, sources
│   ├── Makefile               # backend gate (`make -C backend verify`)
│   ├── migrations/<timestamp>_<name>/{up.sql,down.sql}
│   ├── crates/{domain,application,infrastructure,api}/
│   └── apps/{service,worker}/ # composition roots
├── frontend/                  # Angular app (Angular Material). Builds and tests on its own.
│   ├── package.json  package-lock.json  angular.json
│   ├── proxy.conf.json        # dev server forwards /api to the backend
│   └── src/
├── api/openapi.yaml           # approved contract, shared by both (guardrail G1)
├── docs/{decisions,designs,guardrails,requirements}/
├── deploy/helm/               # chart
├── tests/golden/              # golden dataset (guardrail G2)
├── Makefile                   # root: build, run, release, verify both
├── README.md AGENTS.md CLAUDE.md ARCHITECTURE.md SECURITY.md DESIGN.md LICENSE
```

**Separation rule.** `backend/` and `frontend/` never import from each other. They share only the contract in `api/`. The Angular API client is generated from `api/openapi.yaml`, and the backend is checked against the same file. Neither folder reads files outside itself, except `api/`.

### Dependency direction

```text
   REST adapter (api)      CLI adapter
              \              /
               Application
                    |
                 Domain
                    ^
                    |
             Infrastructure
        (database, SBOM parsers, work-item clients)
```

* `domain` MUST NOT depend on axum, tokio, diesel, clap or infrastructure.
* `application` owns use cases and ports. It MUST NOT depend on HTTP or CLI types.
* `infrastructure` implements ports and owns the database and external systems.
* REST and CLI are adapters. They translate input to application calls and results to output.
* `main.rs` is a composition root only: load configuration, initialize tracing, build dependencies, start.
* No circular dependencies. If two crates need each other, change the boundary.
* The graph query and the reverse lookup sit behind application ports, so their storage can change without changing callers.

## 4. HTTP and async rules

* Handlers are thin: extract, validate, call a use case, map the result.
* Keep HTTP DTOs separate from domain entities and Diesel models.
* Explicit status codes and a consistent error format (RFC 9457).
* Set request body limits, connection limits, timeouts and graceful shutdown.
* Authenticate and authorize centrally in middleware or extractors. Never rely on the client.
* No synchronous locks or blocking file, database or network work on an async executor thread. `spawn_blocking` only for work that is genuinely blocking, not to hide an unsuitable library.
* Bound concurrency and queues. Every spawned task has an owner, cancellation and shutdown behavior, and error handling. Do not detach tasks whose failure affects correctness.
* No unbounded channels, request bodies or in-memory collections.
* No `unwrap()` or `expect()` on request data, configuration, database results or other runtime values.

## 5. CLI rules

* `clap` derive. Commands call application use cases. They never implement business rules or touch Diesel directly.
* Parse, validate, execute and output are separate steps.
* Non-zero exit codes on failure. Machine-readable output on stdout, diagnostics on stderr.
* `--help` documents defaults and environment overrides. No interactive prompts in automation paths.
* Never print credentials, tokens, keys or sensitive configuration.

## 6. PostgreSQL and Diesel rules

* Diesel is the only ORM and query builder unless an ADR allows another.
* `diesel-async` on async paths. No synchronous Diesel on tokio worker threads.
* Models and schema code live in infrastructure.
* Explicit transactions for multi-step atomic work. Keep them short. No remote calls while a transaction is open.
* Parameterized expressions only. Never concatenate untrusted input into SQL.
* Raw SQL (`sql_query`) is allowed only for: setting the tenant on a transaction (`set_config` with a bind parameter), and recursive graph queries. Both use bind parameters and live in one reviewed module each. Anything else needs a stated reason.
* Every tenant table has `tenant_id`, row-level security and `FORCE ROW LEVEL SECURITY` (see [security.md](security.md)). A single wrapper opens a transaction and sets the tenant. No code path may run a tenant query outside it.
* Add indexes from query patterns and measurements, not speculation. Required from the start: the reverse lookup (package version to release) and graph edge indexes.
* Use constraints (`NOT NULL`, `UNIQUE`, foreign keys, `CHECK`) to enforce invariants in the database as well.
* Paginate every collection. No unbounded reads.
* Define and test isolation and concurrency behavior for critical operations (for example, two CI writes for the same release).
* Treat pool exhaustion, timeouts, connection loss and shutdown as normal operational failures.
* Never leak SQL errors, schema names or database details to clients.

### Migrations

* Every schema change has a versioned migration committed with the code change, and needs approval as a behavior or schema change.
* Deterministic, reviewed, safe for the deployment model. Provide `down.sql` where feasible. Where rollback is unsafe, document why and the recovery plan.
* Expand and contract for rolling deployments. No rename, drop or type change that breaks the version currently deployed without a rollout plan. Version N-1 of the application MUST run against the N schema (tested in CI).
* Never edit a migration that may already have been applied. Add a new one.
* Migrations run as a Helm pre-upgrade Job with a lock against concurrent runs. Never run destructive migrations as a side effect of application startup.
* Test on an empty database and, for non-trivial changes, on a representative previous schema with data.
* No secrets or environment-specific data in migrations.

## 7. Input validation and domain modelling

* All external input is untrusted: HTTP, CLI, configuration, database records, files (SBOMs), messages.
* Validate at the boundary before use cases run. `garde` for declarative DTO checks (length, range, format, nesting).
* Domain newtypes with constructors for invariants that must hold afterward (for example `TenantId`, `ReleaseVersion`, `StageId`, `Purl`).
* Validation annotations alone never decide authorization. A valid ID may still point to a missing or foreign resource.
* Validate syntax and meaning. Normalize only where the domain contract defines it (version equality, purl normalization). No silent truncation, coercion or defaulting.
* Validation errors are actionable and reveal no secrets or internals.

## 8. Errors and observability

* `thiserror` for typed errors in domain, application and libraries. Stable error codes at the boundary. No strings as control flow.
* Do not swallow errors. If one is ignored on purpose, say why and emit telemetry where useful.
* `tracing` events and spans with request and trace IDs. Required fields on request spans: `trace_id`, `tenant_id`, `route` (the template, not the raw path).
* Logs MUST NOT contain passwords, tokens, authorization headers, keys, SBOM contents or unredacted secrets. No full request bodies by default.
* Levels: `error` for failed operations needing attention, `warn` for unexpected but handled, `info` for lifecycle and business events, `debug` and `trace` for diagnostics.
* Metrics cover request rate, error rate, latency, pool saturation, job queue health and dependency failures. Label by route template, never by tenant-supplied values.
* `/healthz` (liveness) and `/readyz` (database reachable, migrations applied) are separate.

## 9. Configuration, operations and deployment

* Configuration is typed, validated at startup and fails fast on missing or invalid values. Precedence: CLI flags, environment, config file, defaults.
* No insecure defaults in production.
* Explicit limits for connections, request sizes, timeouts, retries and concurrency.
* Retries are bounded, use backoff, and only apply to idempotent operations or ones protected by an idempotency key.
* Graceful shutdown: stop accepting work, drain or cancel in-flight work within a deadline, close resources. Startup and shutdown are logged.
* A background loop needs a defined lifecycle, schedule, failure behavior and shutdown. SBOM parsing and work-item refresh run in the `worker` binary from a Postgres job queue (`FOR UPDATE SKIP LOCKED`), not in the API pods.
* Helm chart: non-root user, read-only root filesystem, resource requests and limits, probes, network policies, secrets from Kubernetes Secrets. Checks in CI: `helm lint`, `kubeconform`, and an install, upgrade and rollback test on a kind cluster.
* Backups and a tested restore for Postgres, with stated RPO and RTO.

## 10. Dependency, license and source policy

The default is allow-list only. A dependency with an unknown or unapproved license is rejected.

Initial allow-list (confirm with legal): MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unicode-3.0, CC0-1.0.

Without explicit legal and architecture approval, MUST NOT introduce: GPL, AGPL, LGPL and other copyleft licenses; source-available, proprietary, custom or field-of-use licenses; crates with missing, ambiguous or conflicting license metadata; dependencies whose license expression contains an unapproved license. Do not infer a license from a crate's name or badge. Check its declared SPDX expression and bundled notices. Do not delete license files shipped in dependency sources. The project keeps its own license and third-party notices.

`cargo-deny` runs in CI. Starting point for `deny.toml` (check against the pinned version):

```toml
[advisories]
yanked = "deny"

[licenses]
version = 2
confidence-threshold = 0.8
allow = ["MIT", "Apache-2.0", "BSD-2-Clause", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0", "CC0-1.0"]

[bans]
multiple-versions = "warn"
wildcards = "deny"

[sources]
unknown-registry = "deny"
unknown-git = "deny"
```

Do not add broad license exceptions to silence CI. Every exception names the crate, version constraint, license, reason and approver. Run `cargo audit` and `npm audit` as well.

## 11. Rust coding standards

* `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings` (adapt features if `--all-features` is not a valid build).
* No `unwrap()` or `expect()` in production paths. Tests and proven invariants may use them with clear intent.
* No `panic!`, `todo!` or `unimplemented!` in production code.
* Explicit types and small functions over clever abstractions. Borrow before cloning.
* Avoid `Arc<Mutex<T>>` where ownership or message passing works.
* Small public APIs. Document public types and functions.
* Enums for finite state sets, not strings. Exhaustive `match` for domain states.
* Named option structs instead of several boolean arguments.
* Cohesive modules. No generic `utils` dumping grounds.
* No macros unless they clearly cut repetition without hiding behavior.
* No global lint suppression. Scope and explain any `allow` (and see guardrail G6).
* Comments explain why, invariants and non-obvious constraints.
* `unsafe` needs a written safety justification, minimal scope, focused tests and review, and an ADR.

## 12. Testing

Every behavior change includes tests at the right level.

| Level | Covers |
| --- | --- |
| Unit | Domain rules, validation, version ordering, purl normalization, state transitions, error mapping |
| Integration | Use cases and database adapters, row-level security, the three key queries |
| API | Status codes, DTO contract against `api/openapi.yaml`, authn and authz, malformed requests |
| Migration | Empty database, upgrade path, N-1 application on N schema |
| Failure path | Timeouts, unavailable database, invalid configuration, cancellation |
| Security | Cross-tenant access, token abuse, hostile SBOMs, secret redaction |
| Property | Forward lookup and reverse lookup agree. Ingest is idempotent |
| Golden | Fixture SBOMs and releases with expected answers in `tests/golden/` |
| Performance | Generated data at 10x the stated scale with latency limits |

* Deterministic and isolated. No public internet. Use stub servers for work-item systems.
* Disposable databases or isolated schemas for database tests.
* Never pass by weakening assertions or skipping cases. Add a regression test for each fixed bug.
* Test behavior, not private implementation details.

## 13. Architecture decisions and change control

An ADR in `docs/decisions/` is required before:

* adding or replacing a framework or persistence technology (including a graph database);
* changing crate boundaries or dependency direction;
* adding a network protocol, external service or trust boundary;
* changing authentication, authorization, cryptography, secret handling or the tenant isolation model;
* changing the migration or deployment strategy;
* accepting a non-allow-listed license or a new dependency source;
* introducing `unsafe` or a new runtime.

An ADR contains context, decision, alternatives, consequences, security impact, operational impact and rollout plan. The agent MUST NOT write an ADR to justify an implementation that was not approved. If a task needs a decision, present the options and wait.

## 14. Required repository files

| File | Purpose |
| --- | --- |
| `AGENTS.md`, `CLAUDE.md` | Short, mandatory instructions for agents. Link here. |
| `ARCHITECTURE.md` | System context, crate responsibilities, dependency direction, runtime flows |
| `DESIGN.md` | UI design system |
| `backend/deny.toml`, `backend/rust-toolchain.toml`, `backend/rustfmt.toml` | Dependency policy, toolchain pin, formatting |
| `backend/Cargo.toml`, `backend/Cargo.lock` | Workspace, shared versions, lint policy; reproducible resolution |
| `SECURITY.md` | Vulnerability reporting and security expectations |
| `docs/decisions/` | Approved ADRs |
| `backend/migrations/` | Versioned Diesel migrations |
| CI pipeline | Runs the gate below |

### CI gate (`make verify` at the repo root runs the same commands)

```text
# backend/ (make -C backend verify)
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # database tests need a disposable PostgreSQL
cargo deny check
cargo audit                       # to add
# frontend/ (make verify-frontend)
npm ci
npm run format:check              # lint rules to add (ESLint, UI library ban)
npm run test:ci
ng build --configuration production
npm audit --omit=dev --audit-level=high   # blocks on shipped dependencies
npm audit                         # build-tooling advisories: warning, review required
# shared
spectral lint api/openapi.yaml    # to add; plus drift check against utoipa output and oasdiff
helm lint deploy/helm && kubeconform      # to add
```

## 15. Agent completion report

At the end of each implementation task the agent reports:

1. **Changes:** files and behavior changed.
2. **Architecture:** affected components, and confirmation that dependency direction is preserved.
3. **Dependencies:** added or removed crates and features, with license and security review. Say "none" if unchanged.
4. **Database:** migration and schema impact. Say "none" if unchanged.
5. **Security:** validation, authorization, tenant isolation, secrets, unsafe code, threats considered.
6. **Verification:** exact commands run and pass or fail. Separate not-run checks from passed checks.
7. **Exceptions:** every deviation from the guardrails, with the approval or ADR reference. Do not silently waive a rule.

## Reference documentation

Axum, Diesel, diesel-async, Clap, Garde, Tokio, cargo-deny configuration, Rust API Guidelines.
