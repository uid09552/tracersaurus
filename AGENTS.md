# Tracersaurus: agent instructions

Tracersaurus is a multi-tenant release traceability service. It records what was in each release, when it shipped, which dependencies each service version carried (from CycloneDX and SPDX SBOMs), and how components depend on each other. Read [concepts_brief.md](concepts_brief.md) for scope, goals and open questions.

This file is the single source of instructions for all coding agents. `CLAUDE.md` imports it.

## Stack

* Backend: Rust with tokio, axum, diesel and diesel-async, garde, thiserror, tracing, utoipa. Postgres with row-level security for tenant isolation. Full baseline in [architecture.md](docs/guardrails/architecture.md).
* Layers: domain, application, infrastructure, adapters (REST, CLI), composition roots (`backend/apps/`). Dependencies point inward.
* Layout: `backend/` (Rust) and `frontend/` (Angular) are separate. They share only `api/`. Never import across them.
* UI: Angular with Angular Material. See [DESIGN.md](DESIGN.md).
* Delivery: Docker images, Helm chart, Kubernetes. Login through OIDC.

## Read before you change anything

| Topic | File |
| --- | --- |
| All guardrails and their enforcement | [docs/guardrails/README.md](docs/guardrails/README.md) |
| Architecture, frameworks, database, dependencies, testing, ADRs | [docs/guardrails/architecture.md](docs/guardrails/architecture.md) |
| System context and crate map (once it exists) | `ARCHITECTURE.md` |
| API design rules | [docs/guardrails/api-guidelines.md](docs/guardrails/api-guidelines.md) |
| Security rules (OWASP Top 10) | [docs/guardrails/security.md](docs/guardrails/security.md) |
| UI design system | [DESIGN.md](DESIGN.md) |
| Product scope and open questions | [concepts_brief.md](concepts_brief.md) |

## Hard rules (summary; the guardrail files are authoritative)

1. **API specs change only with human approval.** Do not edit `api/**` (the OpenAPI files) unless a human has approved that exact change in this session. Propose the diff and stop.
2. **Behavior changes only with human approval.** A behavior change is any change to what the system does for users or API clients: requirements in `docs/requirements/**`, golden test data in `tests/golden/**`, authorization rules, release or stage semantics, data retention. Refactors, bug fixes that restore documented behavior, and new tests for documented behavior do not need approval. If you cannot tell which kind it is, ask.
3. **Security applies to every web-facing change.** Check the change against [docs/guardrails/security.md](docs/guardrails/security.md) (OWASP Top 10) before you finish. Tenant isolation is never optional.
4. **UI follows Angular Material and [DESIGN.md](DESIGN.md).** No other component library. No custom colors outside the theme tokens.
5. **Do not weaken the quality bar.** No skipped or deleted tests, no `#[allow]` or lint suppressions to get to green, no loosened thresholds. If a test is wrong, say so and ask.
6. **Every requirement has an ID and a test.** Do not write behavior that has no requirement.
7. **Architecture changes need an ADR and human approval.** Adding or replacing a framework, database technology, crate boundary, trust boundary, authentication or tenancy mechanism, license, `unsafe` or runtime needs an approved ADR in `docs/decisions/` first. Present options and wait. Never write an ADR to justify work already done.
8. **Dependencies:** no new direct dependency without a written justification (purpose, why existing crates do not suffice, license, maintenance, advisories, features). Only allow-listed licenses. `Cargo.toml`, `backend/deny.toml`, `backend/rust-toolchain.toml` and `frontend/package.json` changes need approval.
9. **Database:** schema changes need an approved migration. Never edit an applied migration. Expand and contract only.
10. **Out of scope:** CVE matching, storing vulnerability data, creating or editing work items, workflow engines for stages.

## Workflow

Use the Elephant and Goldfish model for design work. Skills live in `.claude/skills/`:

* `elephant`: hold project context and draft specs, designs and plans.
* `goldfish`: review a draft in a fresh context, with no conversation history.

Design documents go in `docs/designs/`. Get a Goldfish review before asking for human approval on a design that touches the API, security, tenancy or release semantics.

## Verification

The gate is one command at the repo root: `make verify` (backend and frontend). `make help` lists all targets: build, release, run, dev, debug. It runs the CI gate listed in [architecture.md](docs/guardrails/architecture.md#ci-gate-make-verify-runs-the-same-commands). Do not report work as done until it passes, and never claim a check passed that you did not run. Report failures with their output.

## Completion report

End every implementation task with the seven-part report from [architecture.md](docs/guardrails/architecture.md#15-agent-completion-report): changes, architecture, dependencies, database, security, verification, exceptions.

## Git

Do not commit or push unless asked. Commits are small and describe one change.
