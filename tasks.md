# Tasks

Implementation order for Tracersaurus. Sources: [README.md](README.md) (planned features), [concepts_brief.md](concepts_brief.md) (review findings, open questions), the guardrails in [docs/guardrails/](docs/guardrails/README.md) and the draft contract [api/openapi.yaml](api/openapi.yaml).

## How to read this

* Phases run in order. A phase starts when the tasks it depends on are done. Tasks inside a phase can run in parallel unless `Needs` says otherwise.
* Every task ends with `make verify` green and the completion report from [architecture.md](docs/guardrails/architecture.md#agent-completion-report).
* **Test-first (G10).** Every implementation task starts with its failing test or scenario (the red run goes in the report), unless it is listed as exempt in [architecture.md](docs/guardrails/architecture.md#test-first-tdd-and-bdd-g10) (scaffolding, configuration, Dockerfiles, Helm and gateway files, styling, generated code). User-visible behavior is specified first as approved Given/When/Then scenarios in `docs/requirements/features/`, so "Done when" in the tables below names the scenarios that must pass.
* **Approval** marks tasks that change the API contract, behavior, schema or architecture. A person approves them before code (guardrails G1, G2, G7, G8).
* Each feature slice delivers backend, API tests, UI and golden or end-to-end tests together. A slice is done when its acceptance checks run in CI, not when the code compiles.
* Status: `[x]` done, `[ ]` open, `[~]` in progress.
* **Issues:** every open task links to its GitHub issue (`T0.2 (#5)`), which holds the detailed specification, acceptance criteria and dependency links. Keep the task row and the issue in step; close the issue when the task is `[x]`.
* **Roles:** two roles, `user` (read and write) and `viewer` (read only), taken from a JWT claim. API keys belong to a person and never exceed their owner's role. `--dev-mode` disables authorization and uses the tenant `demo`. Design: [docs/designs/auth-rbac-mcp.md](docs/designs/auth-rbac-mcp.md).

## Ordering rationale

1. **Decisions before code.** The review's top risks are undefined terms and an untested oracle (brief B1, B2, B7). Agents that guess these will write code that passes its own tests and is still wrong.
2. **Platform before features.** Tenant isolation, auth, errors and pagination are used by every endpoint. Retrofitting row-level security is expensive and risky.
3. **Follow the data dependencies.** Projects → stages → services → versions → stage events → schedule and calendar. Dependencies and SBOMs come after versions, because they hang off versions.
4. **Pipelines early.** API keys come right after versions and stage events, so real CI data can flow in while the read views are built. Keys are created by each person in the settings page.
5. **Read views last within a slice.** The calendar, table, tree and graph views read data the earlier slices write.
6. **Operations from the start, hardening at the end.** Basic Helm and observability come in phase 1. Load tests, a dynamic security scan and backups come before the first release.

---

## Phase 0 — Foundations and decisions

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T0.1 | [x] Repository skeleton: backend (Rust, `serve`, `/healthz`), frontend (Angular, Material), Makefile, guardrails, skills | — | — | `make verify` passes |
| T0.2 ([#5](https://github.com/uid09552/tracersaurus/issues/5)) | [x] **Settle the domain model.** Confirm or change the assumptions in `api/openapi.yaml`: the service version is the release unit (no project-wide release in v1), stage events are append-only, the release-of-record stage, packages are keyed by purl per tenant, a missing stage rule means optional ([ADR 0001](docs/decisions/0001-domain-model.md)) | — | Yes | Decision written in `docs/decisions/0001-domain-model.md` |
| T0.3 ([#6](https://github.com/uid09552/tracersaurus/issues/6)) | [x] Glossary and data model: `docs/requirements/00-glossary.md`, entity diagram, version ordering and equality rules (`1.2` vs `1.2.0`, pre-releases, `v` prefix) | T0.2 | Yes | Every term used in the spec is defined. Version ordering has a table of cases. |
| T0.4 ([#7](https://github.com/uid09552/tracersaurus/issues/7)) | [x] Requirements with IDs (`REQ-<AREA>-NNN`) per feature area, each written as Given/When/Then scenarios in `docs/requirements/features/*.feature` tagged with the ID, covering the happy path, the role cases (viewer, user, anonymous) and the main failure cases | T0.3 | Yes | Every README feature maps to at least one requirement and one scenario; a person has approved the scenarios |
| T0.5 ([#8](https://github.com/uid09552/tracersaurus/issues/8)) | [x] Golden dataset v1: 2 tenants, 3 projects, services, versions, stage events, manual dependencies and a few SBOM fixtures, with expected answers as JSON, written independently of the implementation | T0.3 | Yes | `tests/golden/` exists; expected answers cover schedule, staging, dependents and graph |
| T0.11 ([#9](https://github.com/uid09552/tracersaurus/issues/9)) | [~] **Test-first harness**: BDD runner (`cucumber` crate for backend scenarios against the real application and a disposable database; Playwright for UI scenarios; tool choice per ADR (m)), step-definition skeleton, scenario to requirement-ID traceability check, a failing example scenario proving the loop works, `make verify` runs scenarios | T0.4, T0.7 | Yes (new dependency) | CI fails on a requirement without a scenario, a scenario without an ID, and any ignored or `@wip` scenario on main |
| T0.6 ([#10](https://github.com/uid09552/tracersaurus/issues/10)) | [x] **API contract review and approval.** Run the `goldfish` skill on `api/openapi.yaml`, resolve findings, get human approval | T0.2, T0.6a | Yes | Spec marked approved (version `0.1.0`); review report kept |
| T0.6a ([#11](https://github.com/uid09552/tracersaurus/issues/11)) | [x] **Spec revisions found by the traceability check** (propose as a diff; nothing is applied without approval): (1) `parentPackageId` on `listDependencies`, so a tree node of a package can be expanded in the context of one service version; (2) `GET /service-versions/{id}/dependents` for impact analysis between services (with a matching MCP tool); (3) schedule filters for version, late and text, so the table filters on any column; (4) list endpoints for existing labels and tag keys (autocomplete); (5) `ETag` and `If-Match` on `PATCH` and `PUT` updates, with 412 and 428 responses; (6) `archived` on service versions, to withdraw a wrong version without deleting history; (7) declare `/healthz`, `/readyz` and `/mcp` as outside the contract; (8) tenant provisioning: no endpoint needed ([ADR 0015](docs/decisions/0015-tenant-provisioning.md), operator CLI) | T0.2, T0.10 | Yes | Diff approved; `docs/designs` and `api/openapi.yaml` agree; role matrix and tool table updated |
| T0.7 ([#12](https://github.com/uid09552/tracersaurus/issues/12)) | [x] ADRs: (a) tenant isolation with Postgres row-level security; (b) authentication with OIDC and JWT, two roles (`user`, `viewer`) from a token claim; (c) graph in Postgres, with the measured trigger for reconsidering; (d) SBOM parsing crates (check CycloneDX 1.6 and SPDX 2.3 support); (e) job queue in Postgres; (f) per-user API keys; (g) `--dev-mode` and its safeguards; (h) MCP adapter, transport and SDK; (i) **GraphQL facade: yes or no** (recommended no for v1, see [ADR 0010](docs/decisions/0010-graphql-facade.md)); (j) **persistence library: Diesel or `sqlx`** ([ADR 0011](docs/decisions/0011-persistence-library.md)), decided before T1.3; (k) pg_trgm and tsvector for search, and the trigger for pgGraph or Apache AGE; (l) **gateway**: Apache APISIX in front of the UI, REST and MCP, standalone declarative config or ingress controller, and where JWTs are validated (default: the gateway pre-validates, the backend always validates again and never trusts identity headers from the gateway); (m) test-first practice and the BDD tool (`cucumber` crate for the backend, Playwright for the UI) | T0.2, [design](docs/designs/auth-rbac-mcp.md) | Yes | ADRs 0002 to 0013 accepted, each in `docs/decisions/` (0010 and 0011 are already drafted as proposals) |
| T0.7a ([#13](https://github.com/uid09552/tracersaurus/issues/13)) | [x] **Review and approve [docs/designs/auth-rbac-mcp.md](docs/designs/auth-rbac-mcp.md)** with the `goldfish` skill, and answer its open questions (third role? one identity provider or one per tenant? claim names) | — | Yes | Design approved; questions answered in the ADRs |
| T0.8 ([#14](https://github.com/uid09552/tracersaurus/issues/14)) | [x] CI pipeline running `make verify` on every pull request; `CODEOWNERS` for approval paths; labels `api-change-approved`, `behavior-change-approved` | T0.1 | Yes | A pull request that edits `api/` without the label fails |
| T0.9 ([#15](https://github.com/uid09552/tracersaurus/issues/15)) | [x] Self-host fonts and icons (replace the Google Fonts links in `frontend/src/index.html`) | T0.1 | — | No external requests at page load |
| T0.10 ([#16](https://github.com/uid09552/tracersaurus/issues/16)) | [x] **Decide tenant provisioning.** How does a tenant come to exist in production: a CLI command (`tracersaurus tenant create <name>`, recommended), creation on first login from a token claim, or an operator API? Include who may do it, the reserved name `demo`, and tenant deletion or export | T0.2 | Yes | Decision in an ADR; T0.6a and T1.13 updated |

## Phase 1 — Platform

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T1.1 ([#17](https://github.com/uid09552/tracersaurus/issues/17)) | [x] Crates `domain`, `application`, `infrastructure` with the dependency direction from the architecture guardrails | T0.7 | — | Dependency-direction check in CI |
| T1.2 ([#18](https://github.com/uid09552/tracersaurus/issues/18)) | [x] Typed configuration (file, environment, flags), validated at startup | T1.1 | — | Invalid configuration fails at start with a clear message (test) |
| T1.3 ([#19](https://github.com/uid09552/tracersaurus/issues/19)) | [x] Postgres with the persistence library from ADR (j) (default: Diesel with diesel-async; `sqlx` only if the ADR says so) and a bounded pool; versioned migrations; extensions `pg_trgm` created in a migration; `migrate` CLI command; `/readyz` (database reachable, migrations applied) | T1.1 | Yes (schema) | Migration test on an empty database; `/readyz` returns 503 without a database |
| T1.4 ([#20](https://github.com/uid09552/tracersaurus/issues/20)) | [x] Tenant isolation: `tenants` table, row-level security with `FORCE`, non-owner role, a single transaction wrapper that sets the tenant, schema lint | T1.3, T0.7a | Yes | Lint fails on a table without a policy; a query with no tenant returns zero rows |
| T1.5 ([#21](https://github.com/uid09552/tracersaurus/issues/21)) | [x] JWT authentication and RBAC: validate issuer, audience, expiry, signature and key ID (asymmetric algorithms only); read tenant and role from configurable claims; roles `user` and `viewer`; unknown or missing role means no access; central role check driven by `x-roles` in the spec; user record on first login; `GET /me` | T1.4, T0.7 | — | Negative token tests pass against a containerized identity provider; generated role matrix (every operation as viewer, user, anonymous) matches `x-roles` |
| T1.6 ([#22](https://github.com/uid09552/tracersaurus/issues/22)) | [x] Shared HTTP layer: RFC 9457 problems with `traceId`, cursor pagination, sort and filter parsing, unknown-field rejection, rate limiting | T1.1 | — | API tests for every error shape |
| T1.7 ([#23](https://github.com/uid09552/tracersaurus/issues/23)) | [~] OpenAPI drift check: utoipa output equals `api/openapi.yaml`; Spectral lint; breaking-change check (`oasdiff`) | T0.6, T1.6 | — | CI fails if code and spec differ |
| T1.8 ([#24](https://github.com/uid09552/tracersaurus/issues/24)) | [x] Cross-tenant test harness: for every REST operation in the spec (and later every MCP tool), a second tenant's token gets 404 | T1.5 | — | The harness enumerates the spec, so new endpoints are covered automatically |
| T1.9 ([#25](https://github.com/uid09552/tracersaurus/issues/25)) | [x] Observability: JSON logs with `trace_id` and `tenant_id`, RED metrics by route template (OTLP traces split out, see the pull request) | T1.6 | — | Log redaction test (no tokens or keys in logs) |
| T1.10 ([#26](https://github.com/uid09552/tracersaurus/issues/26)) | [ ] Frontend platform: generated API client from the spec, OIDC login (authorization code with PKCE), app shell (top bar, project switcher, navigation rail), role-aware UI (write controls hidden and disabled for `viewer`), dev-mode banner, light and dark theme, error and empty states, ESLint with the UI-library ban, axe checks in Playwright | T0.6, T1.5 | — | Playwright: log in as user and as viewer, see the right controls; dev-mode banner shown against a dev-mode server; axe passes |
| T1.11 ([#27](https://github.com/uid09552/tracersaurus/issues/27)) | [~] Minimal Helm chart (API, worker, migration job, frontend, gateway config as a ConfigMap and Secret references); kind install, upgrade and rollback test | T1.3, T1.16, T1.17, T1.18 | — | Chart test passes in CI |
| T1.12 ([#28](https://github.com/uid09552/tracersaurus/issues/28)) | [x] **`--dev-mode`**: `tracersaurus serve --dev-mode` disables authentication; every request runs as user `dev`, role `user`, tenant `demo` (created on start). Safeguards: refuse non-loopback binds, refuse if an OIDC issuer is configured, flag only on the command line (no environment variable or config key), startup and periodic warning, `X-Tracersaurus-Dev-Mode` header, `devMode` in `/me`, tenant name `demo` rejected in normal mode | T1.5 | Yes (security) | The nine checks in the design (section 6) run as tests; a Helm chart test fails if `--dev-mode` appears in any template |
| T1.13 ([#29](https://github.com/uid09552/tracersaurus/issues/29)) | [x] **Tenant provisioning** per [ADR 0015](docs/decisions/0015-tenant-provisioning.md): `tracersaurus tenant create <name> [--display-name]` and `tenant list`, run by an operator; name rules `^[a-z][a-z0-9-]{1,61}[a-z0-9]$`, exact match with the token's tenant claim; reserved `demo`, `admin`, `system`, `default`, `public`; a second create of the same name fails; no delete until "Retention and export" is decided | T1.4, T0.10 | Yes (security) | Test: tenant created, a token for it works, a token for an unknown tenant gets 403, `demo` and invalid names rejected |
| T1.14 ([#30](https://github.com/uid09552/tracersaurus/issues/30)) | [~] **Deliver the frontend through the gateway in Kubernetes**: frontend Deployment and Service, APISIX routes `/` to the UI and `/api` and `/mcp` to the service, security headers including a Content-Security-Policy that works with self-hosted fonts, network policy so the backend is reachable only from the gateway | T1.11, T0.9 | — | kind test: UI loads through the ingress and calls `/api/v1/me`; header test |
| T1.15 ([#31](https://github.com/uid09552/tracersaurus/issues/31)) | [ ] **Per-tenant quotas and limits**: stored SBOM bytes, SBOM count, API keys per user, projects and services per tenant, write rate; configurable; breaches return 413 or 429 problems naming the limit | T1.6 | Yes (behavior) | Tests per limit; limits documented in the spec |
| T1.16 ([#32](https://github.com/uid09552/tracersaurus/issues/32)) | [x] **Backend Dockerfile** (`backend/Dockerfile`): multi-stage build with the pinned Rust toolchain and cached dependencies, final image minimal (distroless or equivalent) with a pinned base digest, non-root user, read-only root filesystem compatible, one image for `tracersaurus` (service, worker and `migrate` as commands), `.dockerignore`, no shell and no `--dev-mode` anywhere in the entry point or defaults, no secrets in layers | T0.1 | — | Image builds in CI; container scan clean; a test fails if the image or chart can start with `--dev-mode`; `docker run` prints `--help` and starts `serve` with a database URL |
| T1.17 ([#33](https://github.com/uid09552/tracersaurus/issues/33)) | [x] **Frontend Dockerfile** (`frontend/Dockerfile`): build stage with `npm ci` and the production build, final stage a non-root static web server (for example an unprivileged nginx) with a pinned digest; single-page-app fallback; cache headers for hashed assets; security headers; **runtime configuration** (`/config.json` written at container start from environment variables: OIDC authority, client ID, audience, API base path) so one image works in every environment; `.dockerignore` | T0.9, T1.10 | — | Image builds in CI; container scan clean; a test changes the OIDC settings by environment only and the app picks them up |
| T1.18 ([#34](https://github.com/uid09552/tracersaurus/issues/34)) | [x] **APISIX gateway configuration** (`deploy/apisix/`): declarative standalone config with routes `/` to the frontend, `/api/**` and `/mcp` to the backend. Plugins: request id, CORS for the UI origin, rate limiting per client, request body size limit, security headers, timeouts, Prometheus metrics. Two routes for `/api` and `/mcp`: one matched by the `X-API-Key` header that passes the request through (the backend validates the key), one with the `openid-connect` plugin in bearer-only mode that pre-validates the JWT (issuer, audience, JWKS). The backend still validates everything itself and ignores identity headers set by the gateway. TLS termination. No secrets in the files (placeholders and environment variables) | T0.7, T1.5 | Yes (new trust boundary) | Config linted in CI; kind or compose test: no token gets 401 at the gateway, an invalid token gets 401, a viewer gets 403 on a write, an API key reaches the backend, and a request with a forged identity header is not trusted |
| T1.19 ([#35](https://github.com/uid09552/tracersaurus/issues/35)) | [~] **OIDC integration examples** with guides in `docs/guides/`: (a) **Keycloak**: a test realm export (realm, client for the UI with PKCE, client for the gateway, users `viewer` and `user` in two tenants, protocol mappers for the tenant and role claims), gateway settings, and the matching backend claim configuration; (b) **Auth0**: step-by-step guide with an Action that adds namespaced tenant and role claims to the access token, application and API setup, gateway and backend settings with placeholders only. Both show how roles map to `user` and `viewer` and how a tenant is chosen | T1.18, T1.5 | — | Keycloak example runs in CI against the gateway and the backend; the Auth0 example is checked by config lint only, because it needs an external account (stated in the guide) |
| T1.20 ([#36](https://github.com/uid09552/tracersaurus/issues/36)) | [~] **Local stack with Docker Compose** (`deploy/compose/`): PostgreSQL, backend, worker, frontend, APISIX and Keycloak with the test realm, all from the Dockerfiles; Makefile targets `docker-build`, `stack-up`, `stack-down` and `stack-logs`; the existing `make dev` stays the fast loop without Docker | T1.16, T1.17, T1.18, T1.19 | — | `make stack-up` gives a working login at the gateway; the end-to-end role test from T1.18 runs against it |

## Phase 2 — Projects, labels and search

README: create projects, multi-tenant, labels, search by name or label.

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T2.1 ([#37](https://github.com/uid09552/tracersaurus/issues/37)) | [x] Projects: create, get, update, archive; labels; default stages on creation (`createProject`, `getProject`, `updateProject`) | Phase 1 | Yes (schema) | API and golden tests; duplicate name returns 409 |
| T2.2 ([#38](https://github.com/uid09552/tracersaurus/issues/38)) | [x] Project search by name substring (trigram index), exact name, labels; sorting and paging (`listProjects`); label autocomplete (T0.6a item 4) | T2.1 | — | Golden search cases pass |
| T2.3 ([#39](https://github.com/uid09552/tracersaurus/issues/39)) | [x] UI: project list with search and label chips, create and edit dialogs | T2.2 | — | Playwright: create, label, search, open |

## Phase 3 — Stages and services

README: stages per project, stage rules per service (mandatory, optional), register services, tags.

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T3.1 ([#40](https://github.com/uid09552/tracersaurus/issues/40)) | [x] Stages: create, rename, archive, reorder, release-of-record flag (`listStages`, `createStage`, `updateStage`, `reorderStages`) | T2.1 | Yes (schema) | Rename keeps the ID; exactly one release-of-record stage (tests) |
| T3.2 ([#41](https://github.com/uid09552/tracersaurus/issues/41)) | [x] Services: register, update, archive, tags, optional purl; list with name and tag filters (`createService`, `getService`, `updateService`, `listServices`) | T2.1 | Yes (schema) | Tag filter golden cases pass |
| T3.3 ([#42](https://github.com/uid09552/tracersaurus/issues/42)) | [x] Stage rules per service (`getStageRules`, `setStageRules`) | T3.1, T3.2 | — | Missing rule means optional, per [ADR 0001](docs/decisions/0001-domain-model.md) (test) |
| T3.4 ([#43](https://github.com/uid09552/tracersaurus/issues/43)) | [x] UI: project settings (stages with drag-to-reorder, release-of-record), service list and service detail with tag editor (key autocomplete) and stage rules | T3.1 to T3.3 | — | Playwright flows |

## Phase 4 — Versions, release notes, stage workflow and API keys

README: list service versions, release notes, release staging workflow, API keys for pipelines.

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T4.1 ([#44](https://github.com/uid09552/tracersaurus/issues/44)) | [x] Service versions: idempotent create or update by version string, get, update notes and tags, list with version ordering (`putServiceVersion`, `getServiceVersion`, `updateServiceVersion`, `listServiceVersions`) | T3.2, T0.3 | Yes (schema) | Same PUT twice gives the same result (property test); version sort follows the glossary |
| T4.2 ([#45](https://github.com/uid09552/tracersaurus/issues/45)) | [x] Stage events: planned, released and skipped events, append-only, corrections with `supersedes`, `Idempotency-Key` replay, mandatory-stage skip rejected; derived stage status (`recordStageEvent`, `listStageEvents`) | T4.1, T3.3 | Yes (behavior) | Golden history cases; concurrent conflicting writes handled (test) |
| T4.3 ([#46](https://github.com/uid09552/tracersaurus/issues/46)) | [x] **API keys per user**: create (secret shown once, `trsk_<id>_<secret>`, stored as a hash), list own, revoke own, required expiry (at most 365 days), `lastUsedAt` (`createApiKey`, `listApiKeys`, `revokeApiKey` under `/me/api-keys`); `X-API-Key` authentication; key role capped by the owner's current role at creation and at every use; keys cannot manage keys; rate limit per key and source | T1.5, T0.7 | Yes (security) | Revoked or expired key gets 401; demoted owner means demoted key; a key calling `/me/api-keys` gets 403; no key in logs (tests) |
| T4.4 ([#47](https://github.com/uid09552/tracersaurus/issues/47)) | [x] Staging board: newest released and next planned version per service and stage (`getStagingBoard`) | T4.2 | — | Golden staging answers match |
| T4.5 ([#48](https://github.com/uid09552/tracersaurus/issues/48)) | [x] Pipeline example: a shell script and a GitHub Actions snippet that use an API key to create a version, record a release and (later) upload an SBOM | T4.3 | — | The script runs against the kind deployment in CI |
| T4.6 ([#49](https://github.com/uid09552/tracersaurus/issues/49)) | [x] UI: version list, version detail with a release-notes editor (markdown with preview) and sanitized rendering, version tags, withdraw (archive) a version, stage timeline with history and amend dialog (asks for a reason), staging board, conflict dialog on 412 | T4.1 to T4.4 | — | Playwright flows; XSS fixture in release notes is neutralized |
| T4.7 ([#50](https://github.com/uid09552/tracersaurus/issues/50)) | [x] UI: **Settings page** with profile and role (read-only), my API keys (list with prefix, role, expiry, last use), create key (name, role, expiry; secret shown once with a copy button), revoke key; shows a notice when the server is in dev mode | T4.3, T1.10 | — | Playwright: create a key, see the secret once, revoke it; a viewer can only create viewer keys |
| T4.8 (issue to be created) | [x] Specify release trains, milestones and the timeline: ADR 0018, `docs/requirements/trains.md`, `features/trains.feature`, glossary entries, contract and schema proposal | T4.2 | Yes (behavior, ADR) | A person approves ADR 0018 and REQ-TRN-* |
| T4.9 (issue to be created) | [x] Trains and members: migration, `putTrain`, `getTrain`, `updateTrain`, `listTrains`, member operations, `listVersionTrains`, cross-tenant tests. MCP tools wait for T8b (no MCP crate yet) | T4.8 | Yes (schema, API) | Golden train answers; one version per service enforced under concurrent writers |
| T4.10 (issue to be created) | [x] Milestones: `putMilestone`, `recordMilestoneReached`, `listMilestones`, `deleteMilestone`, derived state and late flag. MCP tools wait for T8b | T4.9 | Yes (schema, API) | REQ-TRN-008 to REQ-TRN-010 tests |
| T4.11 ([#149](https://github.com/uid09552/tracersaurus/issues/149)) | [x] UI: train list and train page (members with stage status, milestones, actions) | T4.9, T4.10 | — | Playwright: create train, add member, record milestone |

## Phase 5 — Calendar and table views

README: calendar with planned and actual release per service, weekly and monthly views; spreadsheet-style table with sort and filter.

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T5.1 ([#51](https://github.com/uid09552/tracersaurus/issues/51)) | [x] Schedule query: entries in a date range, filters by project, service, stage and state, sorting, late flag (`getSchedule`) | T4.2 | — | Golden schedule answers; range limit enforced |
| T5.2 ([#52](https://github.com/uid09552/tracersaurus/issues/52)) | [ ] UI: calendar component (library chosen by ADR, wrapped, themed with tokens) with week and month views, filters in the URL, a table alternative for accessibility | T5.1 | Yes (new dependency) | Playwright: an event appears on the expected date in both views |
| T5.3 ([#53](https://github.com/uid09552/tracersaurus/issues/53)) | [x] UI: table view (`mat-table`) with sorting, column filters, sticky header and cursor paging; CSV export (optional) | T5.1 | — | Playwright: sort and filter assertions on row counts |
| T5.4 (issue to be created) | [x] Timeline read model (`getTimeline`): train bars, milestones, stage windows, range limit, `truncated` | T4.10, T5.1 | Yes (API) | Golden timeline answers; 422 beyond 400 days |
| T5.5 (issue to be created) | [ ] UI: Gantt-like timeline (train bars, milestone markers, stage windows, today line, table alternative); milestones in the release calendar. The library for calendar and Gantt is decided in T5.2 | T5.2, T5.4 | Yes (new dependency, if any) | Playwright: bar and marker positions, late marked, URL filters |

## Phase 6 — Dependencies: register, drill down, tree and graph

README: register dependencies with sub-dependencies, drill-down to dependency versions, tree view.

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T6.1 ([#54](https://github.com/uid09552/tracersaurus/issues/54)) | [x] Packages: purl normalization (`packageurl`), per-tenant package rows, fallback key for packages without a purl | T4.1, T0.7 | Yes (schema) | Normalization cases from the glossary pass |
| T6.2 ([#55](https://github.com/uid09552/tracersaurus/issues/55)) | [x] Manual dependencies: link a version to a package or another service version, idempotent; remove manual links only (`addDependency`, `listDependencies`, `removeDependency`) | T6.1 | Yes (schema) | Removing an SBOM-derived link returns 409 |
| T6.3 ([#56](https://github.com/uid09552/tracersaurus/issues/56)) | [x] Graph query: forward and backward traversal with `WITH RECURSIVE` and `CYCLE` detection, stage filter inside the query, candidates pre-filtered before recursion, depth and node caps, `truncated` flag, statement timeout, behind an application port; edge indexes on both ends with `tenant_id` first (`getDependencyGraph`, `listDependencies` with `parentPackageId`) | T6.2 | — | Cycle fixture terminates; caps tested; latency target met on generated data |
| T6.4 ([#57](https://github.com/uid09552/tracersaurus/issues/57)) | [x] Cross-product resolution: a package whose purl matches a registered service's purl resolves to that service version; unresolved ones are flagged | T6.2, T3.2 | Yes (behavior) | Golden resolution cases |
| T6.5 ([#58](https://github.com/uid09552/tracersaurus/issues/58)) | [ ] UI: drill-down tree (lazy expand with `hasChildren`, package nodes expand through `parentPackageId`), dependents view for a service version, dependency table for a version, graph view (library by ADR, with a node and edge table alternative) | T6.3 | Yes (new dependency) | Playwright: node and edge counts match the golden graph |

## Phase 7 — SBOM upload and extraction

README: SBOM per service version, CycloneDX and SPDX, raw file kept.

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T7.1 ([#59](https://github.com/uid09552/tracersaurus/issues/59)) | [x] Upload endpoint: size limit, content type check, SHA-256 dedupe, raw bytes stored immutably, revision becomes current, 202 with status (`uploadSbom`, `getSbom`, `listSboms`, `downloadSbom`) | T4.1, T0.7d | Yes (schema) | Same bytes twice returns 200 with the same ID; oversize returns 413 |
| T7.2 ([#60](https://github.com/uid09552/tracersaurus/issues/60)) | [x] Worker binary and Postgres job queue (`FOR UPDATE SKIP LOCKED`), with retry limits, a failed state and graceful shutdown | T7.1, T0.7e | — | Failure-path tests; two workers never process one job twice |
| T7.3 ([#61](https://github.com/uid09552/tracersaurus/issues/61)) | [x] CycloneDX JSON 1.4 to 1.6 parser: components, declared licenses and dependency edges into packages and edges; vulnerability and VEX sections ignored | T7.2, T6.1 | — | Fixture corpus: valid, invalid, 2,000 components, cyclic, duplicate references |
| T7.4 ([#62](https://github.com/uid09552/tracersaurus/issues/62)) | [x] SPDX JSON 2.2 and 2.3 parser with the relationship-type mapping table | T7.3 | Yes (behavior: mapping) | Cross-format test: the same software in both formats gives the same graph |
| T7.5 ([#63](https://github.com/uid09552/tracersaurus/issues/63)) | [~] Hostile input limits: nesting depth, component count, string length; streaming parse | T7.3 | — | Hostile corpus rejected with typed errors and no crash |
| T7.6 ([#64](https://github.com/uid09552/tracersaurus/issues/64)) | [ ] UI: upload with progress and result summary, SBOM revisions list, download | T7.1 | — | Playwright: upload a fixture and see its component count |

## Phase 8 — Graph search (asset database)

README: graph search for dependencies like an asset database, tags on dependencies.

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T8.1 ([#65](https://github.com/uid09552/tracersaurus/issues/65)) | [x] Package search by purl, name (trigram), type, version, tag; tag-key autocomplete (`searchPackages`, `getPackage`) | T6.1 | — | Golden search cases |
| T8.2 ([#66](https://github.com/uid09552/tracersaurus/issues/66)) | [ ] Reverse lookup: which service versions contain a package, and which service versions depend on a service version, directly or transitively, with stage status and dates; flattened index for speed (`listPackageDependents`, service-version dependents from T0.6a) | T6.3, T7.3 | Yes (schema: index) | Property test: reverse lookup is the inverse of the forward graph |
| T8.3 ([#67](https://github.com/uid09552/tracersaurus/issues/67)) | [x] Package tags, for example license or source file links (`updatePackageTags`) | T8.1 | — | API tests |
| T8.4 ([#68](https://github.com/uid09552/tracersaurus/issues/68)) | [ ] UI: global search page ("which services contain X"), package detail with dependents table and tags | T8.1 to T8.3 | — | Playwright: search a package and see the golden dependents |

## Phase 8b — MCP server (full use-case coverage)

README: MCP server for AI assistants and agents. Design: [docs/designs/auth-rbac-mcp.md](docs/designs/auth-rbac-mcp.md), section 7 (tool table). It comes after the use cases it exposes, so each tool is a thin call to an existing, tested use case. Read tools and write tools both ship; write tools need role `user`.

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T8b.1 ([#69](https://github.com/uid09552/tracersaurus/issues/69)) | [ ] MCP adapter crate in `backend/crates/` (streamable HTTP at `/mcp`, same service and port) that calls application use cases only (no Diesel, no business rules). Rust MCP SDK chosen by ADR with the dependency review; must expose the REST operations added without a tool so far (`listDependencies`, `addDependency`, `removeDependency`, `getDependencyGraph`, `searchPackages`, `getPackage`, `updatePackageTags`, `listTagKeys`, `uploadSbom`, `listSboms`, `getSbom`, `downloadSbom`) | T0.7, Phase 8 | Yes (new adapter and dependency) | Dependency-direction check passes; MCP initialize and tool listing work |
| T8b.2 ([#70](https://github.com/uid09552/tracersaurus/issues/70)) | [ ] Authentication for MCP: JWT bearer, API key (`X-API-Key` or `Authorization: Bearer trsk_...`), dev mode; same central role check and tenant wrapper as REST | T8b.1, T4.3, T1.12 | — | The role matrix test also covers MCP |
| T8b.3 ([#71](https://github.com/uid09552/tracersaurus/issues/71)) | [ ] **Read tools**: `get_me`, `list_projects`, `get_project`, `list_stages`, `get_staging_board`, `list_services`, `get_service`, `get_stage_rules`, `list_service_versions`, `get_service_version`, `list_stage_events`, `list_dependencies`, `get_dependency_graph`, `list_sboms`, `get_sbom`, `search_packages`, `get_package`, `find_dependents`, `get_schedule` | T8b.2 | Yes (tool contract) | Golden answers through MCP equal the REST answers |
| T8b.4 ([#72](https://github.com/uid09552/tracersaurus/issues/72)) | [ ] **Write tools** (role `user` only): `create_project`, `update_project`, `create_stage`, `update_stage`, `reorder_stages`, `create_service`, `update_service`, `set_stage_rules`, `put_service_version`, `update_service_version`, `record_stage_event`, `add_dependency`, `remove_dependency`, `upload_sbom`, `update_package_tags`. Idempotency keys where REST has them. No delete tools | T8b.3 | Yes (tool contract, behavior) | A viewer's tool list has no write tools and a direct call is denied; write results equal REST results |
| T8b.5 ([#73](https://github.com/uid09552/tracersaurus/issues/73)) | [ ] Tool contract file `api/mcp-tools.json` (names, descriptions, input schemas, read or write, required role) generated from the same DTOs as REST, with a drift check in CI | T8b.4 | Yes (contract) | CI fails if code and file differ |
| T8b.6 ([#74](https://github.com/uid09552/tracersaurus/issues/74)) | [ ] Untrusted content handling: free text (release notes, tags, descriptions, SBOM fields) returned in named fields marked as data in the tool descriptions; size caps per field and per result; `truncated` flags; rate limit per key | T8b.3 | — | Test: a release note containing instructions comes back as plain, capped data |
| T8b.7 ([#75](https://github.com/uid09552/tracersaurus/issues/75)) | [ ] Audit and observability: every tool call logged with tool name, tenant, caller, key `id` and result size (no secrets); metrics per tool | T8b.4 | — | Log test; no key or token in logs |
| T8b.8 ([#76](https://github.com/uid09552/tracersaurus/issues/76)) | [ ] Cross-tenant tests for every MCP tool (second tenant gets not-found) | T8b.4, T1.8 | — | Harness enumerates `api/mcp-tools.json` |
| T8b.9 ([#77](https://github.com/uid09552/tracersaurus/issues/77)) | [ ] MCP protocol conformance test (initialize, list tools, call tool, error cases); setup guide for Claude Code and other MCP clients, including how to create and use an API key and a viewer-only key | T8b.4 | — | Conformance test in CI; guide reviewed with the `goldfish` skill |
| T8b.10 ([#78](https://github.com/uid09552/tracersaurus/issues/78)) | [ ] Decide whether write tools need an extra confirmation argument because assistants can act on injected text | T8b.4 | Yes | Decision recorded in an ADR |

## Phase 9 — Hardening and first release

| ID | Task | Needs | Approval | Done when |
| --- | --- | --- | --- | --- |
| T9.1 ([#79](https://github.com/uid09552/tracersaurus/issues/79)) | [ ] Performance test with generated data at 10x the stated scale; latency limits for schedule, staging, dependents and graph. **If the limits are missed after index and query tuning**, write the ADR comparing pgGraph and Apache AGE ([ARCHITECTURE.md](ARCHITECTURE.md) section 5) | Phase 8 | — | p95 limits met in CI (nightly), or an ADR with measurements |
| T9.2 ([#80](https://github.com/uid09552/tracersaurus/issues/80)) | [ ] Security: OWASP ZAP baseline against the kind deployment through the gateway, container scan of all images, secret scan of the gateway and compose files, `cargo audit`, threat model review | Phase 8 | — | No high findings open |
| T9.3 ([#81](https://github.com/uid09552/tracersaurus/issues/81)) | [ ] Operations: backup and tested restore, RPO and RTO stated, alerts on 401, 403 and 429 bursts and on the job queue, runbook | T1.11 | — | Restore test passes |
| T9.4 ([#82](https://github.com/uid09552/tracersaurus/issues/82)) | [ ] Documentation: user guide, pipeline integration guide, `SECURITY.md`, an updated `ARCHITECTURE.md`, `CHANGELOG.md` | Phase 8 | — | Reviewed with the `goldfish` skill |
| T9.5 ([#83](https://github.com/uid09552/tracersaurus/issues/83)) | [ ] Release 0.1.0: signed images, SBOM of Tracersaurus itself, published Helm chart, release notes | T9.1 to T9.4 | Yes | Tag pushed; installation from the published chart tested |

## Later or not yet confirmed

These came up in the brief but are not in the README feature list. Each needs a decision before it is planned.

* **Project-wide releases** that group service versions ("release 3.4 of the product"). Depends on T0.2.
* **Work-item links** to TFS and Jira (link only, or with cached title and status).
* **Calendar feeds** (iCal) for planned and actual dates.
* **"As of" queries** on history (what was true on a given date).
* **Per-tenant identity providers**, and users in several tenants.
* **Admin actions on other people's keys** (revoke a leaver's keys). Keys stop working when the owner loses access, so this is needed only if that is too slow.
* **GraphQL** (ADR (i)) only if a client needs flexible nested reads.
* **A third role** (for example a tenant administrator) if all users being able to change stages is not acceptable.
* **Retention and export** per tenant.
