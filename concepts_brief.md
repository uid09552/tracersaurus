# Tracersaurus: Release Traceability Service

* **Author:** max rgbg
* **Date:** 2026-12-12

## Overview

Tracersaurus is a multi-tenant web service that records what was in each release of a product, and when it shipped. Release managers and engineers use it.

Per project, it stores:

* Release stages that each tenant can configure (for example int, alpha, prod).
* A planned date and an actual date for each stage of each release.
* The service versions that make up each release.
* Uploaded CycloneDX and SPDX SBOMs, so that the third-party dependencies of each service version can be traced.
* Release notes per version.
* Links to work items (features and bugs) kept in TFS, Jira or other tools. Tracersaurus is not a work-item tracker.

It must answer three questions:

1. What was in release 3.4, and when was it released?
2. Which sub-component versions were in release 3.4?
3. Which releases contain sub-component version 1.2, and on what date?

A dependency graph in the UI shows how sub-components and other products depend on each other.

Constraints from the author:

* Backend in Rust, UI in Angular, Postgres for storage.
* Docker images, deployed with Helm on Kubernetes.
* Login through OIDC.
* Scale: 10-20 tenants, about 20 projects per tenant, about 100 services per project.
* All users of a tenant see the same data. There is no per-project access control.
* The software is built by a fully agentic factory with no human in the loop.
* CVE matching is out of scope. Another system does it.

## Analysis

The seven review lenses (design, codebase details, zoom-out, comprehension, implementation readiness, structure, inventive catalyst) reviewed the concept text only. The repo is empty, so nothing was checked against code. Findings are ordered by risk.

### Blockers: decide before any code

**1. The vocabulary and identity model are undefined.**
The concept uses "service", "component", "version" and "release" without separating them. These are four different things:

* A first-party **Service** is a deployable unit.
* A **ServiceVersion** is one built version of a Service.
* A **Release** is a project-level version such as 3.4.
* A third-party package inside an SBOM.

It is not stated whether "release 3.4" belongs to a project or to a single service. It is also not stated what "contains" means: direct or transitive dependency, and exact version or range. Version equality ("1.2" vs "1.2.0") and ordering are undefined. As written, the three key questions have more than one valid answer.

*Proposal:* write a glossary and a data model first. Use "Service" for the deployable unit and keep "Component" for SBOM entries only. Map each key question to one named query with a sample request and response. A simpler alternative (one component table for both layers) was raised and should be weighed.

**2. Release, stage and date meaning is undefined.**
If a release passes through several stages, each with a planned and actual date, then "when was 3.4 released" has no single answer.

*Proposal:*

* Mark one stage per project as the "release of record". The default is the last stage.
* Give each stage a stable ID. A rename then changes only the label.
* Store actual times as UTC timestamps and planned dates as plain dates.
* Keep stages as an ordered list of names, with no workflow engine or gates.
* Decide whether stages can be skipped, and what happens on a re-release or rollback.

**3. The CI release API has no contract.**
Missing: identifiers, retry behavior, conflict rules, error codes, and CI authentication. OIDC login is for people. CI needs a service account or a client-credentials token with its own role.

*Proposal:* one write path, keyed on (project, release version, stage), used by both CI and the manual fallback.

* Retrying the same request does nothing.
* A request with different content is an explicit, audited amendment.
* Each record notes whether it came from CI or a person, who, and when.
* Errors use RFC 7807 problem bodies that list the valid stages.
* A versioned OpenAPI file is the single source of truth. The Angular client is generated from it, and the build fails if they drift.

**4. Tenant isolation is not specified or testable.**
*Proposal:* one shared schema with a `tenant_id` column on every table, enforced by Postgres row-level security.

* The tenant comes only from the validated token, never from a request parameter.
* The application database role must not own the tables and must not bypass row-level security.
* A query with no tenant set returns zero rows.
* A schema lint fails the build if any table lacks `tenant_id` or a policy.
* Every endpoint, including graph queries, has a test that a second tenant gets a 403 or 404.
* Per-tenant package data. Do not share package rows across tenants.

Also undecided: how the token maps to a tenant, whether one user can belong to several tenants, whether one identity provider serves all tenants, and the role set (for example admin, editor, viewer, ci-writer). Record "no per-project access control" as a deliberate decision.

**5. SBOM identity and format handling are undefined.**

* Do not use `bom-ref` or `SPDXID` as global keys. They are only valid inside one document.
* Use a normalized package URL (purl) as the key, with a flagged fallback key for packages that have none.
* Supported formats for v1: CycloneDX JSON 1.4-1.6, SPDX JSON 2.2 and 2.3. Reject everything else with a typed error.
* Define how SPDX relationship types become graph edges.
* Set a maximum upload size and limits against hostile input (nesting depth, expansion bombs).
* Decide whether a re-upload replaces or adds a revision. The reviewers recommend a new revision.
* Rust SBOM library support is unverified (CycloneDX 1.6, SPDX). Check at selection time.

**6. Data volume and graph queries are unbounded.**
Copying each SBOM per release would produce roughly 400 million rows per year at the stated scale (the design lens's estimate). Raw SBOMs could add about 1 TB per year (the same estimate).

*Proposal:*

* Store one row per package version per tenant, and edges as rows that point to them.
* Store each raw SBOM once, compressed, keyed by its SHA-256 hash. Parsed rows can be rebuilt from the stored bytes.
* Keep a flat lookup from package version to release, so "which releases contain X 1.2" is one indexed read.
* Recursive graph queries need cycle protection, a depth cap, a node cap with a `truncated` flag, and a statement timeout. Suggested starting limits: depth 10, 5,000 nodes, 5 seconds, 10 MB or 10,000 components per SBOM.
* Acceptance test: a generated dataset at ten times the stated scale, with latency limits on the three key questions and the graph endpoint.

This also resolves the Neo4j question as a performance requirement. Postgres must meet the latency targets. If it measurably cannot, revisit the decision.

**7. A no-human factory needs machine-checkable acceptance.**
"Calendar view", "graph visualized" and "release notes" cannot be tested as written. Agents that invent their own meaning will pass their own tests and still be wrong.

*Proposal:*

* Write a small golden dataset first: fixture SBOMs and releases, with the expected answers to the three key questions stored as versioned JSON. An independent author or agent should write it, because errors shared between oracle and code go unnoticed.
* Add property tests: the forward lookup and the reverse lookup agree, and re-ingesting is idempotent.
* Give every requirement an ID. A CI gate fails on any requirement without a test and any test without a requirement.
* UI tests assert the API response and the page structure (Playwright, stable `data-testid` attributes, node and edge counts). They do not compare pixels.
* Use a containerized or mock identity provider in CI, with negative tests (expired token, wrong audience, wrong issuer, unknown key).
* Write the out-of-scope items as negative requirements: no vulnerability fields are stored (vulnerability sections in an SBOM are ignored), and there are no endpoints to create or edit work items.
* Pin the toolchain in a decision record, with one `make verify` command as the gate.

**8. Release history is both fixed and correctable.**
Without a rule, "what was in 3.4" can change over time.

*Proposal:*

* Treat release facts (component set, SBOM hash, actual dates) as an append-only record. A correction is a new entry that supersedes the old one and gives a reason.
* Support "as of a given time" queries and an audit log of manual edits.
* Decide the source of truth for "contents of 3.4": a declared list of service versions, or the SBOM. If both exist, they can disagree.

### Major issues

* **Scope (M1).** The concept bundles six products. Suggested phases: (1) tenancy, login, projects, stages, releases, release contents, the CI endpoint, the three queries, a minimal UI with a calendar; (2) CycloneDX ingestion and a dependency tree; (3) release notes and work-item links; (4) Jira and TFS status cache, SPDX, the graph picture. Open tension: SBOM-based answers (questions 2 and 3) are core, so some SBOM ingestion may have to move into phase 1.
* **Work-item integration (M2).** This is the largest risk of drifting into a tracker. Minimal design: store (system, key, URL) only. If cached title and status are needed, put one adapter per vendor behind a trait in a separate worker, with backoff, a circuit breaker, per-tenant credentials in a Kubernetes Secret, and an allowlist of base URLs against server-side request forgery. Test against stub servers, because the factory has no live Jira or TFS.
* **Background work (M3).** SBOM parsing as an asynchronous job (202 response, status resource, Postgres `SKIP LOCKED` queue, no message broker). CI then has to poll. The alternative is bounded synchronous ingest if a size limit is proven.
* **Operations (M4).** Forward-only migrations in a Helm pre-upgrade Job. A test that version N-1 runs on the version N schema. Chart checks (`helm lint`, `kubeconform`, a kind-cluster install, upgrade and rollback test). Backups with a tested restore. Logs, traces and RED metrics with tenant and trace IDs, plus health endpoints. A conventions document for pagination, error format, retention and version ordering.
* **Calendar and notes (M5).** Release notes need an owner entity (release or service version), a format (sanitized markdown, read-only render, length cap) and an edit audit. Use an existing calendar library.
* **Graph definition (M6).** Define node and edge types, whether the graph is per release or across releases, and render limits. Cross-product edges need a rule that maps an external package to an internal service, with a manual override. Unresolved ones should be shown. Build a lazily expanded tree first, then a graph view. Keep the graph query behind an interface.
* **Structure (M7).** Rust workspace split into domain, use cases, Postgres store, SBOM, integrations, auth, API and worker. Documents: glossary, domain model, requirements per area, OpenAPI, decision records, requirement-to-test manifest. Decision records should list the decisions that agents may not change (tenant isolation, identity model, immutability).

### Contradictions and how they resolve

| Conflict | Resolution |
| --- | --- |
| Machine-checkable tests vs undefined meaning | Golden dataset and executable glossary, written first by an independent author |
| Fixed audit record vs corrections and late CI data | Append-only record with superseding amendments, and content-hash idempotent ingest |
| Simple shared schema vs leak risk in agent-written code | Row-level security, a schema lint and cross-tenant tests |
| Full SBOM detail vs a safe, fast API | Keep raw bytes, parse asynchronously, keep derived data rebuildable |
| Configurable stages vs a single "released" date | Stable stage IDs and one release-of-record stage per project |
| Work-item cache vs "not a tracker" | Link-only, with a disposable cache and a written no-write non-goal |
| Rolling upgrades vs destructive migrations | Expand/contract migrations and an N-1 compatibility test |
| UI cannot be seen by agents vs no human | Test the API contract and page structure, plus a kind smoke test |

### Ideal Final Result

An append-only, content-addressed record of (project, release, stage, component-set hash, date). Every view (calendar, release contents, reverse lookup, graph) is a projection that can be rebuilt from that record and the stored SBOM bytes. The three key questions are each answered by one indexed query, and each has a golden-dataset test.

## Goals vs. Non-Goals

* **In-Scope Goals:**
  * Multi-tenant service with OIDC login, tenant-wide roles and database-enforced tenant isolation.
  * Projects, configurable stages, planned and actual release dates, and a calendar view.
  * Releases composed of service versions, with answers to the three key questions.
  * CycloneDX and SPDX SBOM upload, with dependency and version tracing.
  * A dependency graph in the UI, served from Postgres.
  * Release notes per version.
  * Links to work items in TFS and Jira.
  * An API for CI to record actual releases, with a manual fallback.
  * Rust, Angular, Postgres, Docker, Helm on Kubernetes.
  * Machine-checkable acceptance tests for every requirement.
* **Out-of-Scope Non-Goals:**
  * CVE or vulnerability matching, and storing vulnerability data.
  * Creating or editing work items. Tracersaurus is not a tracker.
  * A stage workflow engine or release gating.
  * Per-project access control.
  * Neo4j or any second datastore, unless Postgres misses the measured targets.

## Alternatives Weighed

* **Neo4j for the dependency graph.** Rejected by author, based on the scale estimate: about 40,000 services and low millions of edges fit Postgres. A second store adds operations and sync cost, and Community Edition has weak tenant isolation. Revisit only if the Postgres graph endpoint misses its latency targets.
* **Schema per tenant or instance per tenant.** Not chosen. For 10-20 tenants a shared schema with row-level security is cheaper to run, but it needs the lint and cross-tenant tests listed above. Not yet confirmed by the author.
* **One component table for both first-party services and SBOM packages.** Raised by the zoom-out lens as a simpler model. Open.
* **Full import of work items from TFS and Jira.** Not chosen in this draft: stale copies and sync bugs. Link-only is the default. The cached-status option is still open.
* **Synchronous SBOM ingest.** Possible if a size limit is proven. Asynchronous ingest is the reviewers' default.

## Key Decisions & Staging for Next Steps

Decided by the author:

* Stack: Rust, Angular, Postgres, Docker, Helm on Kubernetes.
* OIDC login. All users of a tenant share one view.
* Stages are configurable per tenant.
* No CVE matching. Dependency and version tracing only.
* Fully agentic development, so acceptance tests carry the quality bar.
* Postgres for the graph, pending the measured targets.

Decided after the review (see [docs/designs/auth-rbac-mcp.md](docs/designs/auth-rbac-mcp.md)): two roles (`user`, `viewer`) from a JWT claim; API keys owned by a person and managed in the settings page; a full MCP server (read and write tools); `--dev-mode` with the tenant `demo`. The role set mentioned under blocker 4 above is superseded by this.

Open and needed before drafting:

1. Is a release a project-level set of (service, version) pairs, with each service version's SBOM carrying the sub-components?
2. Which date answers "when was 3.4 released": the date of the release-of-record stage, or the last stage reached?
3. One identity provider for all tenants, or one per tenant? Can a user belong to several tenants?
4. Which Jira and TFS variants matter in v1? Is a cached title and status needed in v1, or are key and URL enough?
5. Does an SBOM re-upload create a new revision (reviewers' recommendation) or replace the old one?
6. Which phase boundary: does CycloneDX ingestion belong in phase 1?

Next steps once these are settled: run `/egm:egm-draft` to produce the formal design, starting with the glossary, data model and golden dataset.
