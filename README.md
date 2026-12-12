# Tracersaurus

Tracersaurus is an open-source release traceability service. It records what went into each release of your products, when each release was planned and when it actually shipped, and which dependencies each part carried.

> **Status: concept stage.** There is no code yet. This README describes the intended tool. Scope, open questions and review findings are in [concepts_brief.md](concepts_brief.md).

## The problem

Release information is spread across work trackers (TFS, Jira), CI pipelines, SBOM files and release notes in wikis. Months after a release, simple questions take hours to answer:

* What was in release 3.4, and when did it ship?
* Which version of each sub-component was in 3.4?
* Where did sub-component version 1.2 ship, and on what date?

## The idea

Tracersaurus keeps one tenant-scoped record that links four things:

1. **Releases and stages.** Each project defines its own stages (for example int, alpha, prod). Every release has a planned date and an actual date per stage, shown in a calendar.
2. **Release contents.** A release is made of service versions. CI records the actual release through the API. A person can enter it by hand.
3. **SBOMs.** You upload CycloneDX or SPDX files for a service version. Tracersaurus stores them unchanged and extracts the dependencies, so you can trace a package version to every release that contained it.
4. **Work and notes.** Releases link to features and bugs in your existing trackers and carry release notes.

A dependency graph in the UI shows how services and other products depend on each other.

## Planned features

None of these exist yet. Phasing is not decided; see [concepts_brief.md](concepts_brief.md).

### Tenants, projects and search

* **Multi-tenant.** Each tenant sees only its own data.
* **Projects.** Create projects within a tenant. Projects carry labels.
* **Search.** Find projects by name or by label.

### Services and dependencies

* **Services.** Register services inside a project.
* **Dependencies.** Register dependencies of a service, including their own sub-dependencies, which form a graph.
* **Service versions.** List all versions of a service.
* **Drill-down.** Select a service to see its dependencies and the version of each dependency that the service contains. Continue down into sub-dependencies.
* **Tree view.** Browse dependencies as an expandable tree.
* **Graph search.** Query the dependency graph like an asset database, for example "which services contain package X".
* **Tags.** Attach key-value tags to services, versions and dependencies, for example to point to open-source license files or source locations.

### Releases, notes and SBOMs

* **Release notes** per service version.
* **SBOM per service version.** Upload CycloneDX or SPDX. The raw file is kept and the dependencies are extracted from it.

### Stages and release workflow

* **Stages per project.** Each project defines its own stages, for example dev, qa, alpha, prod.
* **Stage rules per service.** A stage can be mandatory or optional for each service. An optional stage may be skipped.
* **Staging view.** Shows on which stage each service version currently is.

### Calendar and tables

* **Release calendar** with planned and actual release dates per service. Switch between weekly and monthly views.
* **Table view** with dates, in the style of a spreadsheet: sorting and filtering on any column.

### API and automation

* **REST API** to read everything and to write from pipelines.
* **API keys** for pipelines. A pipeline uses one to update service versions, record stage changes, upload SBOMs and link dependencies.

## What it is not

* Not a work tracker. It links to TFS or Jira. It does not create or edit work items.
* Not a vulnerability scanner. It stores no CVE data. Use a scanner on the SBOMs.
* Not a deployment tool. It records releases. It does not perform them.

## Design in brief

* **Multi-tenant.** Roughly 10-20 tenants, each with about 20 projects and about 100 services per project. All users in a tenant see the same data. Tenants are isolated in the database with Postgres row-level security.
* **Stack.** Rust (axum, diesel), Postgres, Angular with Angular Material, OIDC login, Docker images, a Helm chart for Kubernetes.
* **Dependency graph** is served from Postgres. A separate graph database is not planned.
* **Release history is append-only.** A correction is a new entry with a reason, so the answer to "what was in 3.4" does not silently change.
* **API first.** The contract is in [api/](api/). Code and the generated UI client follow it.

## How it is built

The project is developed by AI coding agents under written guardrails. People decide what the system does. Agents decide how and prove it with tests.

* [AGENTS.md](AGENTS.md) and [CLAUDE.md](CLAUDE.md): instructions for agents.
* [docs/guardrails/](docs/guardrails/README.md): approval rules, architecture, API guidelines, security (OWASP Top 10).
* [DESIGN.md](DESIGN.md): UI design system.
* `.claude/skills/`: the `elephant` skill drafts designs, the `goldfish` skill reviews them in a fresh context.

## Repository layout

| Path | Purpose |
| --- | --- |
| `backend/` | Rust workspace: HTTP service and CLI (`tracersaurus serve`). Builds and tests on its own. |
| `frontend/` | Angular app with Angular Material. Builds and tests on its own. |
| `api/` | OpenAPI contract shared by both. Changes need human approval. |
| `docs/` | Guardrails, designs, requirements, decisions |
| `concepts_brief.md` | Scope, review findings, open questions |

The backend and the frontend never import from each other. They share only the contract in `api/`. More directories (`backend/migrations/`, `deploy/`) will appear with the first implementation. See [architecture.md](docs/guardrails/architecture.md) for the planned layout.

## Getting started

Required tools: Rust (via [rustup](https://rustup.rs); the version is pinned in `backend/rust-toolchain.toml`), `cargo-deny`, Node.js 20.19+, 22.12+ or 24+, and `make`.

```sh
make check-tools   # verify the tools are installed
make install       # install frontend dependencies
make dev           # backend on 127.0.0.1:8080, UI on http://localhost:4200 (proxies /api)
make debug         # same, with debug logs, Rust backtraces and source maps
make release       # optimized backend binary and production UI bundle
make verify        # all checks
make help          # every target
```

## Contributing

Read [AGENTS.md](AGENTS.md) first. It applies to people as well as agents. API, behavior and architecture changes need an approved proposal before code.

## License

[MIT](LICENSE).
