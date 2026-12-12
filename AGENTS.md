# Tracersaurus: agent instructions

Multi-tenant release traceability service: what was in each release, when it shipped, which dependencies each service version carried (CycloneDX and SPDX SBOMs), how components depend on each other. Scope and open questions: [concepts_brief.md](concepts_brief.md). Order of work: [tasks.md](tasks.md). `CLAUDE.md` imports this file.

## Stack and layout

* `backend/` Rust (tokio, axum, diesel and diesel-async, garde, thiserror, tracing, utoipa), Postgres with row-level security. `frontend/` Angular with Angular Material. They share only `api/`; never import across them. Docker, Helm, Kubernetes, OIDC login.
* Layers: domain, application, infrastructure, adapters (REST, MCP, CLI), composition roots in `backend/apps/`. Dependencies point inward.

## Read first

| Topic | File |
| --- | --- |
| Guardrails and their enforcement | [docs/guardrails/README.md](docs/guardrails/README.md) |
| What the system is: layers, stack, data design | [ARCHITECTURE.md](ARCHITECTURE.md) |
| Rules: layering, database, dependencies, testing, ADRs | [docs/guardrails/architecture.md](docs/guardrails/architecture.md) |
| Why choices were made (ADRs) | [docs/decisions/](docs/decisions/README.md) |
| API rules / security (OWASP) / UI | [api-guidelines.md](docs/guardrails/api-guidelines.md), [security.md](docs/guardrails/security.md), [DESIGN.md](DESIGN.md) |
| Auth, roles, API keys, dev mode, MCP | [docs/designs/auth-rbac-mcp.md](docs/designs/auth-rbac-mcp.md) |

## Hard rules (the guardrail files are authoritative)

1. **API specs change only with human approval.** Do not edit `api/**` unless a person approved that exact change in this session; propose the diff and stop. Do not write to `api/` or any protected path through shell commands (`sed -i`, redirection, scripts) to avoid the prompt; use the edit tool so the diff is shown. The hook that asks on shell writes is a backstop, not permission.
2. **Behavior changes only with human approval:** anything that changes what the system does for users or API clients (`docs/requirements/**`, `tests/golden/**`, authorization rules, release or stage semantics, retention). Refactors, fixes that restore documented behavior, and tests for documented behavior need none. Unsure: ask.
3. **Security:** check every web-facing change against [security.md](docs/guardrails/security.md). Tenant isolation is never optional.
4. **UI:** Angular Material and [DESIGN.md](DESIGN.md) only. No other component library, no colors outside theme tokens.
5. **Do not weaken the quality bar:** no skipped or deleted tests, no lint suppressions to get green, no loosened thresholds. If a test is wrong, say so and ask.
6. **Work test-first.** Write the test, see it fail, then write the code (TDD); a bug fix starts with a failing regression test. User-visible behavior is specified as Given/When/Then scenarios in `docs/requirements/features/` (BDD) that a person approves; never edit a scenario to make it pass. Every requirement has an ID and a scenario or test; no behavior without a requirement. Exemptions (scaffolding, config, Docker, Helm, styling, generated code, spikes) are listed in [architecture.md](docs/guardrails/architecture.md#test-first-tdd-and-bdd-g10).
7. **Architecture changes need an approved ADR** in `docs/decisions/` first (framework, database technology, crate or trust boundary, authentication or tenancy, license, `unsafe`, runtime). Present options and wait. Never write an ADR to justify finished work.
8. **Dependencies:** justify every new direct dependency in writing (purpose, why existing crates fall short, license, maintenance, advisories, features). Allow-listed licenses only. Changes to `Cargo.toml`, `backend/deny.toml`, `backend/rust-toolchain.toml` and `frontend/package.json` need approval.
9. **Database:** schema changes need an approved migration. Never edit an applied one. Expand and contract only.
10. **Authentication:** roles are `user` and `viewer`. Never add a path that skips the role or tenant check. `--dev-mode` is the only sanctioned bypass and keeps its safeguards; never pass it in the Dockerfile, Helm chart, CI deployment or any shared environment.
11. **MCP tools** call use cases only and follow the REST roles. A new use case needs its REST operation and MCP tool (or a written reason it has none) in the same approved change.
12. **Out of scope:** CVE matching, storing vulnerability data, creating or editing work items, stage workflow engines.

## Workflow

Design work uses the Elephant and Goldfish model (`.claude/skills/`): `elephant` holds context and drafts into `docs/designs/`; `goldfish` reviews in a fresh context. Get a Goldfish review before asking for approval on a design that touches the API, security, tenancy or release semantics.

## Verification and reporting

`make verify` at the repo root is the gate (`make help` lists targets). Do not report work done until it passes, and never claim a check passed that you did not run. End every implementation task with the seven-part report in [architecture.md](docs/guardrails/architecture.md#agent-completion-report).

## Git

Do not commit or push unless asked. Small commits, one change each.
